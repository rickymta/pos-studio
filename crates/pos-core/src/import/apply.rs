//! Kiểm tra (chỉ đọc, trên `&Connection`) và áp dụng (trong một transaction) nội dung đã đọc.
//!
//! `validate` dựng ra [`Plan`] cùng danh sách lỗi theo dòng; `apply` chỉ chạy khi không có lỗi,
//! và ghi qua các hàm `*_tx` của catalog, `ledger::post` và `add_supplier_debt`.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};

use super::read::{
    CategoryRow, CustomerRow, OpeningRow, ParsedWorkbook, ProductRow, SupplierRow, UnitRow,
    norm_header,
};
use super::template::{S_DANH_MUC, S_DON_VI, S_HANG_HOA, S_KHACH, S_NCC, S_TON, h};
use super::{ImportCounts, ImportIssue};
use crate::auth::{Actor, Permission};
use crate::catalog::categories::{self, NewCategory};
use crate::catalog::customers::{self, CustomerPatch, NewCustomer};
use crate::catalog::industries;
use crate::catalog::products::{self, ProductInput, ProductUnitInput};
use crate::catalog::suppliers::{self, NewSupplier, SupplierPatch};
use crate::db::WriteCtx;
use crate::error::CoreError;
use crate::ids::new_id;
use crate::inventory::ledger::{self, LotRef, Movement, MovementKind};
use crate::purchasing::add_supplier_debt;
use crate::sales::add_customer_debt;
use crate::text::normalize_barcode;

const MAX_MONEY: i64 = 1_000_000_000_000;

// ===== Kế hoạch =====

#[derive(Debug)]
pub(crate) struct IndNode {
    pub name: String,
    /// `None` = sẽ tạo mới.
    pub id: Option<String>,
}

#[derive(Debug)]
pub(crate) struct CatNode {
    pub industry: usize,
    pub parent: Option<usize>,
    pub name: String,
    pub id: Option<String>,
    /// Dòng `DanhMuc` sinh ra danh mục này (0 nếu đã có sẵn).
    pub row: u32,
}

#[derive(Debug)]
pub(crate) struct PlanSupplier {
    pub row: u32,
    pub existing: Option<String>,
    pub new: NewSupplier,
    pub patch: SupplierPatch,
    pub debt: Option<i64>,
}

#[derive(Debug)]
pub(crate) struct PlanCustomer {
    pub row: u32,
    pub existing: Option<String>,
    pub new: NewCustomer,
    pub patch: CustomerPatch,
    pub debt: Option<i64>,
}

#[derive(Debug)]
pub(crate) struct PlanProduct {
    pub row: u32,
    pub existing: Option<String>,
    /// `category_id` luôn `None`; danh mục thật nằm ở `category` và được điền lúc áp dụng.
    pub input: ProductInput,
    pub category: Option<usize>,
}

#[derive(Debug, Clone)]
pub(crate) enum Target {
    Planned(usize),
    Existing(String),
}

#[derive(Debug)]
pub(crate) struct PlanOpening {
    pub row: u32,
    pub target: Target,
    pub lot: LotRef,
    pub qty_milli: i64,
    pub amount: i64,
}

#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub industries: Vec<IndNode>,
    pub categories: Vec<CatNode>,
    pub suppliers: Vec<PlanSupplier>,
    pub customers: Vec<PlanCustomer>,
    pub products: Vec<PlanProduct>,
    pub openings: Vec<PlanOpening>,
    pub counts: ImportCounts,
}

// ===== Danh mục trong bộ nhớ =====

struct Cats {
    inds: Vec<IndNode>,
    nodes: Vec<CatNode>,
}

impl Cats {
    fn load(conn: &Connection) -> Result<Cats, CoreError> {
        let mut inds = Vec::new();
        let mut ind_index: HashMap<String, usize> = HashMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, name FROM industries WHERE deleted_at IS NULL ORDER BY sort, name, id",
            )?;
            for row in
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                let (id, name) = row?;
                ind_index.insert(id.clone(), inds.len());
                inds.push(IndNode { name, id: Some(id) });
            }
        }
        let mut nodes = Vec::new();
        let mut node_index: HashMap<String, usize> = HashMap::new();
        let rows: Vec<(String, String, Option<String>, String)> = {
            let mut stmt = conn.prepare(
                "SELECT id, industry_id, parent_id, name FROM categories \
                 WHERE deleted_at IS NULL ORDER BY sort, name, id",
            )?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<Result<_, _>>()?
        };
        // Cha có thể nằm sau con trong kết quả: dựng theo nhiều lượt cho tới khi hết.
        let mut pending = rows;
        while !pending.is_empty() {
            let before = pending.len();
            let mut rest = Vec::new();
            for (id, industry_id, parent_id, name) in pending {
                let parent = match &parent_id {
                    None => None,
                    Some(p) => match node_index.get(p) {
                        Some(i) => Some(*i),
                        None => {
                            rest.push((id, industry_id, parent_id, name));
                            continue;
                        }
                    },
                };
                let Some(&industry) = ind_index.get(&industry_id) else {
                    continue;
                };
                node_index.insert(id.clone(), nodes.len());
                nodes.push(CatNode {
                    industry,
                    parent,
                    name,
                    id: Some(id),
                    row: 0,
                });
            }
            if rest.len() == before {
                break;
            }
            pending = rest;
        }
        Ok(Cats { inds, nodes })
    }

    fn find_industry(&self, key: &str) -> Option<usize> {
        self.inds.iter().position(|i| norm_header(&i.name) == key)
    }

    fn ensure_industry(&mut self, name: &str) -> usize {
        let key = norm_header(name);
        self.find_industry(&key).unwrap_or_else(|| {
            self.inds.push(IndNode {
                name: name.trim().to_string(),
                id: None,
            });
            self.inds.len() - 1
        })
    }

    /// Mọi danh mục (ở mọi cấp) của ngành `industry` có tên chuẩn hoá là `key`.
    fn named(&self, industry: usize, key: &str) -> Vec<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.industry == industry && norm_header(&n.name) == key)
            .map(|(i, _)| i)
            .collect()
    }

    /// Danh mục theo tên đơn, hoặc theo đường dẫn `Cha > Con > ...` tính từ danh mục gốc của ngành
    /// (M2-R13). Lỗi là thông điệp tiếng Việt nêu rõ phần bị thiếu.
    fn resolve(&self, industry: usize, cat: &str, industry_name: &str) -> Result<usize, String> {
        if cat.contains('>') {
            let mut parent: Option<usize> = None;
            let mut walked: Vec<&str> = Vec::new();
            for seg in cat.split('>').map(str::trim) {
                if seg.is_empty() {
                    return Err(format!("đường dẫn danh mục \"{cat}\" có phần để trống"));
                }
                walked.push(seg);
                match self.child(industry, parent, &norm_header(seg)) {
                    Some(n) => parent = Some(n),
                    None => {
                        return Err(format!(
                            "không tìm thấy danh mục \"{seg}\" (đường dẫn \"{}\") trong ngành \"{industry_name}\" (thêm vào sheet DanhMuc)",
                            walked.join(" > ")
                        ));
                    }
                }
            }
            return parent.ok_or_else(|| format!("đường dẫn danh mục \"{cat}\" không hợp lệ"));
        }
        match self.named(industry, &norm_header(cat)).as_slice() {
            [] => Err(format!(
                "danh mục \"{cat}\" chưa có trong ngành \"{industry_name}\" (thêm vào sheet DanhMuc)"
            )),
            [one] => Ok(*one),
            _ => Err(format!(
                "có nhiều danh mục tên \"{cat}\" trong ngành \"{industry_name}\"; hãy ghi đường dẫn đầy đủ, ví dụ \"Cha > {cat}\""
            )),
        }
    }

    fn child(&self, industry: usize, parent: Option<usize>, key: &str) -> Option<usize> {
        self.nodes.iter().position(|n| {
            n.industry == industry && n.parent == parent && norm_header(&n.name) == key
        })
    }

    fn add(&mut self, industry: usize, parent: Option<usize>, name: &str, row: u32) -> usize {
        self.nodes.push(CatNode {
            industry,
            parent,
            name: name.trim().to_string(),
            id: None,
            row,
        });
        self.nodes.len() - 1
    }
}

// ===== Báo lỗi =====

struct Issues(Vec<ImportIssue>);

impl Issues {
    fn add(&mut self, sheet: &str, row: u32, column: Option<&str>, message: impl Into<String>) {
        self.0.push(ImportIssue {
            sheet: sheet.to_string(),
            row,
            column: column.map(String::from),
            message: message.into(),
        });
    }

    fn add_error(&mut self, sheet: &str, row: u32, e: &CoreError) {
        let (column, message) = explain_error(e);
        self.add(sheet, row, column, message);
    }
}

/// Cột và thông điệp tiếng Việt cho một lỗi của core khi nó xảy ra ở sheet `HangHoa`.
pub(crate) fn explain_error(e: &CoreError) -> (Option<&'static str>, String) {
    match e {
        CoreError::ValidationFailed { field, reason } => match field.as_str() {
            "name" => (Some(h::NAME), reason.clone()),
            "sku" => (Some(h::SKU), reason.clone()),
            "brand" => (Some(h::BRAND), reason.clone()),
            "base_unit" => (Some(h::BASE_UNIT), reason.clone()),
            "scale_plu" => (Some(h::PLU), reason.clone()),
            "min_stock_milli" => (Some(h::MIN_STOCK), reason.clone()),
            "description" => (Some(h::DESCRIPTION), reason.clone()),
            "barcodes" => (Some(h::BARCODE), reason.clone()),
            "units" => (None, format!("đơn vị tính: {reason}")),
            _ => (None, reason.clone()),
        },
        CoreError::DuplicateBarcode { .. } => (Some(h::BARCODE), e.message()),
        CoreError::DuplicateSku => (Some(h::SKU), e.message()),
        CoreError::DuplicateScalePlu => (Some(h::PLU), e.message()),
        CoreError::PermissionDenied { permission } if permission == "product.view_cost" => {
            (Some(h::COST), e.message())
        }
        other => (None, other.message()),
    }
}

/// Báo lỗi ở sheet `NhaCungCap` và đánh dấu dòng là hỏng.
fn fail(issues: &mut Issues, ok: &mut bool, row: u32, column: &str, message: &str) {
    fail_at(issues, S_NCC, ok, row, column, message);
}

/// Báo lỗi ở một ô của `sheet` và đánh dấu dòng là hỏng.
fn fail_at(issues: &mut Issues, sheet: &str, ok: &mut bool, row: u32, column: &str, message: &str) {
    issues.add(sheet, row, Some(column), message);
    *ok = false;
}

fn round_div(a: i128, b: i128) -> i128 {
    let half = b / 2;
    if a >= 0 {
        (a + half) / b
    } else {
        (a - half) / b
    }
}

fn too_long(s: &str, max: usize) -> bool {
    s.chars().count() > max
}

// ===== Kiểm tra =====

pub(crate) fn validate(
    conn: &Connection,
    actor: &Actor,
    parsed: &ParsedWorkbook,
) -> Result<(Plan, Vec<ImportIssue>), CoreError> {
    let mut issues = Issues(parsed.issues.clone());
    let mut plan = Plan::default();

    let cats = plan_categories(conn, &parsed.categories, &mut issues)?;
    let supplier_plans = plan_suppliers(conn, actor, &parsed.suppliers, &mut issues)?;
    let customer_plans = plan_customers(conn, actor, &parsed.customers, &mut issues)?;
    let (products, bad_skus) = plan_products(conn, actor, parsed, &cats, &mut issues)?;
    let openings = plan_openings(
        conn,
        actor,
        &parsed.opening,
        &products,
        &bad_skus,
        &mut issues,
    )?;

    plan.counts.industries_created = cats.inds.iter().filter(|i| i.id.is_none()).count() as u32;
    plan.counts.categories_created = cats.nodes.iter().filter(|n| n.id.is_none()).count() as u32;
    plan.counts.suppliers_created = supplier_plans
        .iter()
        .filter(|s| s.existing.is_none())
        .count() as u32;
    plan.counts.suppliers_updated = supplier_plans
        .iter()
        .filter(|s| s.existing.is_some())
        .count() as u32;
    plan.counts.opening_debt_rows =
        supplier_plans.iter().filter(|s| s.debt.is_some()).count() as u32;
    plan.counts.customers_created = customer_plans
        .iter()
        .filter(|c| c.existing.is_none())
        .count() as u32;
    plan.counts.customers_updated = customer_plans
        .iter()
        .filter(|c| c.existing.is_some())
        .count() as u32;
    plan.counts.opening_customer_debt_rows =
        customer_plans.iter().filter(|c| c.debt.is_some()).count() as u32;
    plan.counts.products_created = products.iter().filter(|p| p.existing.is_none()).count() as u32;
    plan.counts.products_updated = products.iter().filter(|p| p.existing.is_some()).count() as u32;
    plan.counts.opening_stock_rows = openings.len() as u32;
    plan.industries = cats.inds;
    plan.categories = cats.nodes;
    plan.suppliers = supplier_plans;
    plan.customers = customer_plans;
    plan.products = products;
    plan.openings = openings;
    Ok((plan, issues.0))
}

fn plan_categories(
    conn: &Connection,
    rows: &[CategoryRow],
    issues: &mut Issues,
) -> Result<Cats, CoreError> {
    let mut cats = Cats::load(conn)?;
    for r in rows.iter().filter(|r| !r.bad) {
        if too_long(&r.industry, 120) {
            issues.add(S_DANH_MUC, r.row, Some(h::INDUSTRY), "tối đa 120 ký tự");
            continue;
        }
        let Some(name) = &r.name else {
            // Chỉ có ngành hàng: tạo ngành nếu chưa có.
            cats.ensure_industry(&r.industry);
            continue;
        };
        if too_long(name, 120) || r.parent.as_deref().is_some_and(|p| too_long(p, 120)) {
            issues.add(S_DANH_MUC, r.row, Some(h::CATEGORY), "tối đa 120 ký tự");
            continue;
        }
        let ind = cats.ensure_industry(&r.industry);
        let parent = match &r.parent {
            None => None,
            Some(p) => {
                let found = cats.named(ind, &norm_header(p));
                match found.as_slice() {
                    [] => Some(cats.add(ind, None, p, r.row)),
                    [one] => Some(*one),
                    _ => {
                        issues.add(
                            S_DANH_MUC,
                            r.row,
                            Some(h::PARENT),
                            format!("có nhiều danh mục tên \"{p}\" trong ngành này, không biết chọn danh mục nào làm cha"),
                        );
                        continue;
                    }
                }
            }
        };
        if cats.child(ind, parent, &norm_header(name)).is_none() {
            cats.add(ind, parent, name, r.row);
        }
    }
    Ok(cats)
}

fn plan_suppliers(
    conn: &Connection,
    actor: &Actor,
    rows: &[SupplierRow],
    issues: &mut Issues,
) -> Result<Vec<PlanSupplier>, CoreError> {
    // M2-R12: ghi nhà cung cấp cần thêm `partner.edit`.
    if let Some(first) = rows.first()
        && let Err(e) = actor.require(Permission::PartnerEdit)
    {
        issues.add(S_NCC, first.row, None, e.message());
        return Ok(Vec::new());
    }
    struct Existing {
        id: String,
        has_ledger: bool,
    }
    let mut existing: Vec<Existing> = Vec::new();
    let mut by_code: HashMap<String, usize> = HashMap::new();
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    {
        let with_ledger: HashSet<String> = {
            let mut stmt = conn.prepare("SELECT DISTINCT supplier_id FROM supplier_debt_ledger")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        let mut stmt = conn.prepare(
            "SELECT id, code, name FROM suppliers WHERE deleted_at IS NULL ORDER BY code",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (id, code, name) = row?;
            by_code.insert(code.to_lowercase(), existing.len());
            by_name
                .entry(norm_header(&name))
                .or_default()
                .push(existing.len());
            existing.push(Existing {
                has_ledger: with_ledger.contains(&id),
                id,
            });
        }
    }

    let mut out = Vec::new();
    let mut seen_codes: HashSet<String> = HashSet::new();
    let mut touched: HashMap<usize, u32> = HashMap::new();
    let mut seen_new_names: HashSet<String> = HashSet::new();
    let mut debt_permission_reported = false;
    for r in rows.iter().filter(|r| !r.bad) {
        let mut ok = true;
        if too_long(&r.name, 120) {
            fail(issues, &mut ok, r.row, h::SUP_NAME, "tối đa 120 ký tự");
        }
        if too_long(&r.phone, 30) {
            fail(issues, &mut ok, r.row, h::SUP_PHONE, "tối đa 30 ký tự");
        }
        if too_long(&r.address, 255) {
            fail(issues, &mut ok, r.row, h::SUP_ADDRESS, "tối đa 255 ký tự");
        }
        if too_long(&r.note, 1000) {
            fail(issues, &mut ok, r.row, h::SUP_NOTE, "tối đa 1000 ký tự");
        }
        if r.tax_code.as_deref().is_some_and(|t| too_long(t, 20)) {
            fail(issues, &mut ok, r.row, h::SUP_TAX, "tối đa 20 ký tự");
        }
        if r.code.as_deref().is_some_and(|c| too_long(c, 30)) {
            fail(issues, &mut ok, r.row, h::SUP_CODE, "tối đa 30 ký tự");
        }

        // Khớp nhà cung cấp có sẵn: theo mã, hoặc theo tên khi không có mã.
        let found: Option<usize> = match &r.code {
            Some(code) => {
                let key = code.to_lowercase();
                if !seen_codes.insert(key.clone()) {
                    fail(
                        issues,
                        &mut ok,
                        r.row,
                        h::SUP_CODE,
                        "mã NCC bị lặp trong file",
                    );
                }
                by_code.get(&key).copied()
            }
            None => {
                let key = norm_header(&r.name);
                match by_name.get(&key).map(Vec::as_slice) {
                    Some([one]) => Some(*one),
                    Some(_) => {
                        fail(
                            issues,
                            &mut ok,
                            r.row,
                            h::SUP_NAME,
                            "có nhiều nhà cung cấp trùng tên, hãy điền Mã NCC để chỉ rõ",
                        );
                        None
                    }
                    None => {
                        if !seen_new_names.insert(key) {
                            fail(
                                issues,
                                &mut ok,
                                r.row,
                                h::SUP_NAME,
                                "tên NCC bị lặp trong file (không có mã)",
                            );
                        }
                        None
                    }
                }
            }
        };
        if let Some(i) = found
            && let Some(first) = touched.insert(i, r.row)
        {
            fail(
                issues,
                &mut ok,
                r.row,
                h::SUP_NAME,
                &format!("nhà cung cấp này đã xuất hiện ở dòng {first}"),
            );
        }

        if r.opening_debt.is_some() {
            if let Err(e) = actor.require(Permission::PartnerDebt) {
                if !debt_permission_reported {
                    debt_permission_reported = true;
                    issues.add(S_NCC, r.row, Some(h::SUP_DEBT), e.message());
                }
                ok = false;
            } else if found.is_some_and(|i| existing[i].has_ledger) {
                fail(
                    issues,
                    &mut ok,
                    r.row,
                    h::SUP_DEBT,
                    "nhà cung cấp đã có phát sinh công nợ, không nhập nợ đầu kỳ lần nữa",
                );
            }
        }
        if !ok {
            continue;
        }
        out.push(PlanSupplier {
            row: r.row,
            existing: found.map(|i| existing[i].id.clone()),
            new: NewSupplier {
                code: r.code.clone(),
                name: r.name.clone(),
                phone: Some(r.phone.clone()),
                address: Some(r.address.clone()),
                tax_code: r.tax_code.clone(),
                note: Some(r.note.clone()),
            },
            patch: SupplierPatch {
                name: Some(r.name.clone()),
                phone: Some(r.phone.clone()),
                address: Some(r.address.clone()),
                tax_code: Some(r.tax_code.clone()),
                note: Some(r.note.clone()),
            },
            debt: r.opening_debt,
        });
    }
    Ok(out)
}

/// Khách hàng: khớp theo `Mã KH` (không phân biệt hoa thường); trống mã thì luôn tạo mới.
fn plan_customers(
    conn: &Connection,
    actor: &Actor,
    rows: &[CustomerRow],
    issues: &mut Issues,
) -> Result<Vec<PlanCustomer>, CoreError> {
    if let Some(first) = rows.first()
        && let Err(e) = actor.require(Permission::PartnerEdit)
    {
        issues.add(S_KHACH, first.row, None, e.message());
        return Ok(Vec::new());
    }
    // mã (chữ thường) → (id, đã có phát sinh công nợ)
    let mut by_code: HashMap<String, (String, bool)> = HashMap::new();
    {
        let with_ledger: HashSet<String> = {
            let mut stmt = conn.prepare("SELECT DISTINCT customer_id FROM customer_debt_ledger")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        let mut stmt = conn.prepare("SELECT id, code FROM customers WHERE deleted_at IS NULL")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (id, code) = row?;
            let has_ledger = with_ledger.contains(&id);
            by_code.insert(code.to_lowercase(), (id, has_ledger));
        }
    }

    let mut out = Vec::new();
    let mut seen_codes: HashSet<String> = HashSet::new();
    let mut debt_permission_reported = false;
    for r in rows.iter().filter(|r| !r.bad) {
        let mut ok = true;
        for (column, value, max) in [
            (h::CUS_NAME, r.name.as_str(), 120),
            (h::CUS_PHONE, r.phone.as_str(), 30),
            (h::CUS_ADDRESS, r.address.as_str(), 255),
            (h::CUS_NOTE, r.note.as_str(), 1000),
            (h::CUS_CODE, r.code.as_deref().unwrap_or(""), 30),
        ] {
            if too_long(value, max) {
                let message = format!("tối đa {max} ký tự");
                fail_at(issues, S_KHACH, &mut ok, r.row, column, &message);
            }
        }

        let found = match &r.code {
            Some(code) => {
                let key = code.to_lowercase();
                if !seen_codes.insert(key.clone()) {
                    fail_at(
                        issues,
                        S_KHACH,
                        &mut ok,
                        r.row,
                        h::CUS_CODE,
                        "mã KH bị lặp trong file",
                    );
                }
                by_code.get(&key).cloned()
            }
            None => None,
        };

        if r.opening_debt.is_some() {
            if let Err(e) = actor.require(Permission::PartnerDebt) {
                if !debt_permission_reported {
                    debt_permission_reported = true;
                    issues.add(S_KHACH, r.row, Some(h::CUS_DEBT), e.message());
                }
                ok = false;
            } else if found.as_ref().is_some_and(|(_, has_ledger)| *has_ledger) {
                fail_at(
                    issues,
                    S_KHACH,
                    &mut ok,
                    r.row,
                    h::CUS_DEBT,
                    "khách hàng đã có phát sinh công nợ, không nhập nợ đầu kỳ lần nữa",
                );
            }
        }
        if !ok {
            continue;
        }
        out.push(PlanCustomer {
            row: r.row,
            existing: found.map(|(id, _)| id),
            new: NewCustomer {
                code: r.code.clone(),
                name: r.name.clone(),
                phone: Some(r.phone.clone()),
                address: Some(r.address.clone()),
                note: Some(r.note.clone()),
            },
            patch: CustomerPatch {
                name: Some(r.name.clone()),
                phone: Some(r.phone.clone()),
                address: Some(r.address.clone()),
                note: Some(r.note.clone()),
            },
            debt: r.opening_debt,
        });
    }
    Ok(out)
}

/// Trả các sản phẩm đã lên kế hoạch cùng tập mã hàng (chữ thường) của dòng bị lỗi, để các
/// sheet khác không báo thêm lỗi tham chiếu dây chuyền.
fn plan_products(
    conn: &Connection,
    actor: &Actor,
    parsed: &ParsedWorkbook,
    cats: &Cats,
    issues: &mut Issues,
) -> Result<(Vec<PlanProduct>, HashSet<String>), CoreError> {
    let existing: HashMap<String, String> = {
        let mut stmt = conn.prepare("SELECT id, sku FROM products WHERE deleted_at IS NULL")?;
        stmt.query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, String>(0)?)))?
            .map(|r| r.map(|(sku, id)| (sku.to_lowercase(), id)))
            .collect::<Result<_, _>>()?
    };

    let mut bad_skus: HashSet<String> = HashSet::new();
    let mut seen_skus: HashMap<String, u32> = HashMap::new();
    let mut units_by_sku: HashMap<String, Vec<&UnitRow>> = HashMap::new();
    for u in &parsed.units {
        let key = u.sku.to_lowercase();
        if u.bad {
            bad_skus.insert(key.clone());
        }
        units_by_sku.entry(key).or_default().push(u);
    }
    for p in &parsed.products {
        let key = p.sku.to_lowercase();
        if key.is_empty() {
            continue;
        }
        if seen_skus.insert(key.clone(), p.row).is_some() {
            issues.add(S_HANG_HOA, p.row, Some(h::SKU), "mã hàng bị lặp trong file");
            bad_skus.insert(key.clone());
        }
        if p.bad {
            bad_skus.insert(key);
        }
    }
    for (sku, units) in &units_by_sku {
        if !seen_skus.contains_key(sku) {
            for u in units.iter().filter(|u| !u.bad && !u.sku.is_empty()) {
                issues.add(
                    S_DON_VI,
                    u.row,
                    Some(h::SKU),
                    format!("mã hàng \"{}\" không có trong sheet HangHoa", u.sku),
                );
            }
        }
    }

    let mut out: Vec<PlanProduct> = Vec::new();
    let mut file_barcodes: HashMap<String, String> = HashMap::new();
    let mut file_plu: HashMap<String, String> = HashMap::new();
    for p in &parsed.products {
        let key = p.sku.to_lowercase();
        if p.bad || bad_skus.contains(&key) {
            continue;
        }
        let units = units_by_sku.get(&key).map(Vec::as_slice).unwrap_or(&[]);
        let found = existing.get(&key).map(String::as_str);
        let mut ok = true;

        // Danh mục: cả hai cột trống = chưa phân loại.
        let category = match (&p.industry, &p.category) {
            (None, None) => None,
            (Some(_), None) => {
                issues.add(
                    S_HANG_HOA,
                    p.row,
                    Some(h::CATEGORY),
                    "có Ngành hàng thì phải có Danh mục",
                );
                ok = false;
                None
            }
            (None, Some(_)) => {
                issues.add(
                    S_HANG_HOA,
                    p.row,
                    Some(h::INDUSTRY),
                    "có Danh mục thì phải có Ngành hàng",
                );
                ok = false;
                None
            }
            (Some(ind), Some(cat)) => match cats.find_industry(&norm_header(ind)) {
                None => {
                    issues.add(
                        S_HANG_HOA,
                        p.row,
                        Some(h::INDUSTRY),
                        format!("ngành hàng \"{ind}\" chưa có (thêm vào sheet DanhMuc)"),
                    );
                    ok = false;
                    None
                }
                Some(i) => match cats.resolve(i, cat, ind) {
                    Ok(node) => Some(node),
                    Err(message) => {
                        issues.add(S_HANG_HOA, p.row, Some(h::CATEGORY), message);
                        ok = false;
                        None
                    }
                },
            },
        };

        let input = build_input(conn, p, units, found)?;

        // Mã vạch và mã cân không được lặp giữa các hàng trong file.
        for code in input.units.iter().flat_map(|u| &u.barcodes) {
            let code = normalize_barcode(code);
            if let Some(other) = file_barcodes.insert(code.clone(), key.clone())
                && other != key
            {
                issues.add(
                    S_HANG_HOA,
                    p.row,
                    Some(h::BARCODE),
                    format!("mã vạch {code} đã dùng cho hàng {other} trong file"),
                );
                ok = false;
            }
        }
        if let Some(plu) = &input.scale_plu
            && let Some(other) = file_plu.insert(plu.clone(), key.clone())
            && other != key
        {
            issues.add(
                S_HANG_HOA,
                p.row,
                Some(h::PLU),
                format!("mã PLU {plu} đã dùng cho hàng {other} trong file"),
            );
            ok = false;
        }

        if let Err(e) = products::precheck(conn, actor, found, &input) {
            issues.add_error(S_HANG_HOA, p.row, &e);
            ok = false;
        }
        if !ok {
            bad_skus.insert(key);
            continue;
        }
        out.push(PlanProduct {
            row: p.row,
            existing: found.map(String::from),
            input,
            category,
        });
    }

    Ok((out, bad_skus))
}

/// Dựng `ProductInput` từ dòng `HangHoa` và các dòng `DonVi` cùng mã hàng. Khi sửa hàng có sẵn,
/// đơn vị cơ bản giữ id cũ (theo hệ số 1000) và đơn vị quy đổi khớp theo tên.
fn build_input(
    conn: &Connection,
    p: &ProductRow,
    units: &[&UnitRow],
    existing_id: Option<&str>,
) -> Result<ProductInput, CoreError> {
    let old: Vec<(String, String, i64)> = match existing_id {
        None => Vec::new(),
        Some(id) => {
            let mut stmt = conn.prepare(
                "SELECT id, name, factor_milli FROM product_units \
                 WHERE product_id = ?1 AND deleted_at IS NULL",
            )?;
            stmt.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_, _>>()?
        }
    };
    let base_id = old.iter().find(|u| u.2 == 1000).map(|u| u.0.clone());
    let any_default_sale = units.iter().any(|u| u.default_sale);
    let any_default_purchase = units.iter().any(|u| u.default_purchase);
    let mut inputs = vec![ProductUnitInput {
        id: base_id.clone(),
        name: p.base_unit.clone(),
        factor_milli: 1000,
        sale_price: p.sale_price,
        last_purchase_price: p.cost,
        for_purchase: true,
        for_sale: true,
        is_default_purchase: !any_default_purchase,
        is_default_sale: !any_default_sale,
        barcodes: p.barcodes.clone(),
    }];
    for u in units {
        let id = old
            .iter()
            .find(|o| o.1.to_lowercase() == u.name.to_lowercase() && Some(&o.0) != base_id.as_ref())
            .map(|o| o.0.clone());
        inputs.push(ProductUnitInput {
            id,
            name: u.name.clone(),
            factor_milli: u.factor_milli,
            sale_price: u.sale_price,
            last_purchase_price: u.cost,
            for_purchase: u.for_purchase,
            for_sale: u.for_sale,
            is_default_purchase: u.default_purchase,
            is_default_sale: u.default_sale,
            barcodes: u.barcodes.clone(),
        });
    }
    Ok(ProductInput {
        sku: Some(p.sku.clone()),
        name: p.name.clone(),
        category_id: None,
        brand: p.brand.clone(),
        base_unit: p.base_unit.clone(),
        track_lot: p.track_lot,
        is_weighed: p.is_weighed,
        scale_plu: p.plu.clone(),
        min_stock_milli: p.min_stock_milli,
        description: p.description.clone(),
        active: p.active,
        units: inputs,
    })
}

fn plan_openings(
    conn: &Connection,
    actor: &Actor,
    rows: &[OpeningRow],
    products: &[PlanProduct],
    bad_skus: &HashSet<String>,
    issues: &mut Issues,
) -> Result<Vec<PlanOpening>, CoreError> {
    let planned: HashMap<String, usize> = products
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.input.sku.as_ref().map(|s| (s.to_lowercase(), i)))
        .collect();
    let with_stock: HashSet<String> = {
        let mut stmt = conn.prepare("SELECT DISTINCT product_id FROM stock_ledger")?;
        stmt.query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };

    let mut out = Vec::new();
    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    let mut permission_reported = false;
    for r in rows.iter().filter(|r| !r.bad) {
        if !permission_reported && let Err(e) = actor.require(Permission::StocktakeBalance) {
            permission_reported = true;
            issues.add(S_TON, r.row, None, e.message());
        }
        if permission_reported {
            continue;
        }
        let key = r.sku.to_lowercase();
        if bad_skus.contains(&key) {
            continue;
        }
        // Hàng trong file, hoặc hàng có sẵn trong hệ thống.
        let (target, existing_id, track_lot) = if let Some(&i) = planned.get(&key) {
            let p = &products[i];
            (Target::Planned(i), p.existing.clone(), p.input.track_lot)
        } else {
            let found: Option<(String, bool)> = conn
                .query_row(
                    "SELECT id, track_lot FROM products WHERE sku = ?1 COLLATE NOCASE \
                     AND deleted_at IS NULL",
                    [&r.sku],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .ok();
            match found {
                Some((id, track_lot)) => (Target::Existing(id.clone()), Some(id), track_lot),
                None => {
                    issues.add(
                        S_TON,
                        r.row,
                        Some(h::SKU),
                        format!("không tìm thấy mã hàng \"{}\"", r.sku),
                    );
                    continue;
                }
            }
        };
        let mut ok = true;
        if existing_id
            .as_ref()
            .is_some_and(|id| with_stock.contains(id))
        {
            issues.add(
                S_TON,
                r.row,
                Some(h::SKU),
                "hàng đã có phát sinh kho, không nhập tồn đầu kỳ lần nữa",
            );
            ok = false;
        }
        let lot = if track_lot {
            match &r.expiry {
                Some(expiry) => LotRef::ByExpiry {
                    lot_no: r.lot_no.clone(),
                    expiry_date: expiry.clone(),
                },
                None => {
                    issues.add(
                        S_TON,
                        r.row,
                        Some(h::EXPIRY),
                        "hàng theo lô phải có hạn dùng",
                    );
                    ok = false;
                    LotRef::None
                }
            }
        } else {
            if r.lot_no.is_some() || r.expiry.is_some() {
                issues.add(
                    S_TON,
                    r.row,
                    Some(if r.lot_no.is_some() {
                        h::LOT
                    } else {
                        h::EXPIRY
                    }),
                    "hàng không theo lô, hãy để trống Số lô và Hạn dùng",
                );
                ok = false;
            }
            LotRef::None
        };
        let dedupe = (
            key,
            r.lot_no.clone().unwrap_or_default(),
            r.expiry.clone().unwrap_or_default(),
        );
        if ok && !seen.insert(dedupe) {
            issues.add(
                S_TON,
                r.row,
                Some(h::SKU),
                "hàng này đã có dòng tồn đầu kỳ cùng số lô và hạn dùng ở phía trên",
            );
            ok = false;
        }
        let amount = round_div(r.qty_milli as i128 * r.unit_cost as i128, 1000);
        if amount > MAX_MONEY as i128 {
            issues.add(
                S_TON,
                r.row,
                Some(h::UNIT_COST),
                "giá trị tồn (số lượng x giá vốn) vượt giới hạn cho phép",
            );
            ok = false;
        }
        if ok {
            out.push(PlanOpening {
                row: r.row,
                target,
                lot,
                qty_milli: r.qty_milli,
                amount: amount as i64,
            });
        }
    }
    Ok(out)
}

// ===== Áp dụng =====

pub(crate) struct ApplyFailure {
    pub sheet: &'static str,
    pub row: u32,
    pub error: CoreError,
}

impl ApplyFailure {
    fn at(sheet: &'static str, row: u32) -> impl FnOnce(CoreError) -> ApplyFailure {
        move |error| ApplyFailure { sheet, row, error }
    }
}

/// Ghi toàn bộ kế hoạch theo thứ tự: ngành, danh mục, nhà cung cấp, khách hàng, hàng, tồn đầu
/// kỳ, nợ đầu kỳ (NCC rồi khách).
/// Lỗi trả kèm vị trí; caller phải rollback transaction.
pub(crate) fn apply(ctx: &WriteCtx, plan: &Plan) -> Result<(), ApplyFailure> {
    let mut ind_ids: Vec<String> = Vec::with_capacity(plan.industries.len());
    for node in &plan.industries {
        ind_ids.push(match &node.id {
            Some(id) => id.clone(),
            None => industries::create_tx(ctx, &node.name, None)
                .map_err(ApplyFailure::at(S_DANH_MUC, 0))?,
        });
    }
    let mut cat_ids: Vec<String> = Vec::with_capacity(plan.categories.len());
    for node in &plan.categories {
        cat_ids.push(match &node.id {
            Some(id) => id.clone(),
            None => categories::create_tx(
                ctx,
                &NewCategory {
                    industry_id: ind_ids[node.industry].clone(),
                    parent_id: node.parent.map(|p| cat_ids[p].clone()),
                    name: node.name.clone(),
                    sort: None,
                },
            )
            .map_err(ApplyFailure::at(S_DANH_MUC, node.row))?,
        });
    }

    let mut supplier_ids: Vec<String> = Vec::with_capacity(plan.suppliers.len());
    for s in &plan.suppliers {
        let id = match &s.existing {
            Some(id) => {
                suppliers::update_tx(ctx, id, &s.patch).map_err(ApplyFailure::at(S_NCC, s.row))?;
                id.clone()
            }
            None => suppliers::create_tx(ctx, &s.new).map_err(ApplyFailure::at(S_NCC, s.row))?,
        };
        supplier_ids.push(id);
    }

    let mut customer_ids: Vec<String> = Vec::with_capacity(plan.customers.len());
    for c in &plan.customers {
        let id = match &c.existing {
            Some(id) => {
                customers::update_tx(ctx, id, &c.patch)
                    .map_err(ApplyFailure::at(S_KHACH, c.row))?;
                id.clone()
            }
            None => customers::create_tx(ctx, &c.new).map_err(ApplyFailure::at(S_KHACH, c.row))?,
        };
        customer_ids.push(id);
    }

    let mut product_ids: Vec<String> = Vec::with_capacity(plan.products.len());
    for p in &plan.products {
        let mut input = p.input.clone();
        input.category_id = p.category.map(|c| cat_ids[c].clone());
        let id = match &p.existing {
            Some(id) => {
                products::update_tx(ctx, id, &input)
                    .map_err(ApplyFailure::at(S_HANG_HOA, p.row))?;
                id.clone()
            }
            None => {
                products::create_tx(ctx, &input).map_err(ApplyFailure::at(S_HANG_HOA, p.row))?
            }
        };
        product_ids.push(id);
    }

    let batch = new_id();
    for o in &plan.openings {
        let product_id = match &o.target {
            Target::Planned(i) => &product_ids[*i],
            Target::Existing(id) => id,
        };
        ledger::post(
            ctx,
            &Movement {
                product_id,
                lot: o.lot.clone(),
                qty_delta_milli: o.qty_milli,
                kind: MovementKind::Opening,
                ref_type: "import",
                ref_id: &batch,
                ref_line_id: None,
                amount: Some(o.amount),
            },
        )
        .map_err(ApplyFailure::at(S_TON, o.row))?;
    }

    for (s, id) in plan.suppliers.iter().zip(&supplier_ids) {
        if let Some(debt) = s.debt {
            add_supplier_debt(
                ctx,
                id,
                debt,
                "opening",
                Some("import"),
                Some(&batch),
                "Nợ đầu kỳ (nhập từ Excel)",
            )
            .map_err(ApplyFailure::at(S_NCC, s.row))?;
        }
    }
    for (c, id) in plan.customers.iter().zip(&customer_ids) {
        if let Some(debt) = c.debt {
            add_customer_debt(
                ctx,
                id,
                debt,
                "opening",
                Some("import"),
                Some(&batch),
                "Nợ đầu kỳ (nhập từ Excel)",
            )
            .map_err(ApplyFailure::at(S_KHACH, c.row))?;
        }
    }
    Ok(())
}
