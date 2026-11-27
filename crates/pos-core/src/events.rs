//! Sự kiện miền sinh từ `change_log` (N5): sau mỗi [`Db::write`](crate::db::Db::write) đã
//! commit, `Db` đọc các dòng `change_log` mới (theo `seq`) và dịch ra [`DomainEvent`] đặt vào
//! hộp thư; tầng API lấy ra bằng `Db::take_events` rồi phát cho các thiết bị.
//!
//! Sự kiện **không mang dữ liệu** (spec 8): chỉ loại, danh sách id, `seq` và thiết bị gây ra
//! thay đổi. Client tự gọi lại API để lấy dữ liệu theo quyền của mình. Trigger đã phủ mọi bảng
//! đồng bộ nên không sót; test quét `sqlite_master` giữ cho bảng mới cũng có sự kiện.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{Connection, params_from_iter};

use crate::error::CoreError;

/// Loại sự kiện; thứ tự khai báo là thứ tự sự kiện trong một lần ghi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventKind {
    ProductChanged,
    PriceChanged,
    StockChanged,
    CatalogChanged,
    SupplierChanged,
    PurchaseChanged,
    StocktakeChanged,
    InvoiceChanged,
    SaleReturnChanged,
    CustomerChanged,
    ShiftChanged,
    CashChanged,
    SettingsChanged,
    UserChanged,
    DeviceChanged,
    DeviceRevoked,
}

impl EventKind {
    pub const ALL: &'static [EventKind] = &[
        EventKind::ProductChanged,
        EventKind::PriceChanged,
        EventKind::StockChanged,
        EventKind::CatalogChanged,
        EventKind::SupplierChanged,
        EventKind::PurchaseChanged,
        EventKind::StocktakeChanged,
        EventKind::InvoiceChanged,
        EventKind::SaleReturnChanged,
        EventKind::CustomerChanged,
        EventKind::ShiftChanged,
        EventKind::CashChanged,
        EventKind::SettingsChanged,
        EventKind::UserChanged,
        EventKind::DeviceChanged,
        EventKind::DeviceRevoked,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            EventKind::ProductChanged => "product.changed",
            EventKind::PriceChanged => "price.changed",
            EventKind::StockChanged => "stock.changed",
            EventKind::CatalogChanged => "catalog.changed",
            EventKind::SupplierChanged => "supplier.changed",
            EventKind::PurchaseChanged => "purchase.changed",
            EventKind::StocktakeChanged => "stocktake.changed",
            EventKind::InvoiceChanged => "invoice.changed",
            EventKind::SaleReturnChanged => "sale_return.changed",
            EventKind::CustomerChanged => "customer.changed",
            EventKind::ShiftChanged => "shift.changed",
            EventKind::CashChanged => "cash.changed",
            EventKind::SettingsChanged => "settings.changed",
            EventKind::UserChanged => "user.changed",
            EventKind::DeviceChanged => "device.changed",
            EventKind::DeviceRevoked => "device.revoked",
        }
    }
}

/// Một sự kiện của một lần ghi: mọi dòng `change_log` cùng loại được gộp lại.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainEvent {
    pub kind: EventKind,
    /// Id thực thể bị đổi (không trùng; `settings.changed` mang **khoá** cài đặt). Rỗng khi
    /// `truncated`.
    pub ids: Vec<String>,
    /// `true` khi quá nhiều id (hoặc không tra được): client làm mới cả loại.
    pub truncated: bool,
    /// `seq` `change_log` lớn nhất của nhóm.
    pub seq: i64,
    /// Thiết bị đã ghi (actor của lần ghi).
    pub origin_device_id: String,
}

/// Bảng đồng bộ cố ý không sinh sự kiện.
pub const IGNORED_TABLES: &[&str] = &["audit_log"];

/// Mỗi sự kiện mang tối đa từng này id; nhiều hơn thì `ids = []`, `truncated = true`.
pub const MAX_EVENT_IDS: usize = 200;

/// Một lần ghi có hơn từng này dòng `change_log` (vd. nhập Excel lớn) thì bỏ tra id: mỗi loại
/// một sự kiện `truncated`.
pub const MAX_LOOKUP_ROWS: usize = 5_000;

/// Số id mỗi truy vấn tra bảng cha.
const LOOKUP_BATCH: usize = 500;

/// Cách lấy id sự kiện từ id dòng `change_log`.
#[derive(Debug, Clone, Copy)]
enum IdSource {
    /// Chính id dòng.
    Row,
    /// Truy vấn trả `(id dòng, id sự kiện)`; được nối thêm `(?, ?, …)`.
    Query(&'static str),
}

/// Bảng → (loại sự kiện, cách lấy id).
fn table_rule(table: &str) -> Option<(EventKind, IdSource)> {
    use EventKind::*;
    use IdSource::*;
    Some(match table {
        "products" => (ProductChanged, Row),
        "product_units" => (
            ProductChanged,
            Query("SELECT id, product_id FROM product_units WHERE id IN"),
        ),
        "product_barcodes" => (
            ProductChanged,
            Query("SELECT id, product_id FROM product_barcodes WHERE id IN"),
        ),
        "product_images" => (
            ProductChanged,
            Query("SELECT id, product_id FROM product_images WHERE id IN"),
        ),
        "stock_ledger" => (
            StockChanged,
            Query("SELECT id, product_id FROM stock_ledger WHERE id IN"),
        ),
        "stock_lots" => (
            StockChanged,
            Query("SELECT id, product_id FROM stock_lots WHERE id IN"),
        ),
        "product_cost" => (
            StockChanged,
            Query("SELECT id, product_id FROM product_cost WHERE id IN"),
        ),
        "lots" => (
            StockChanged,
            Query("SELECT id, product_id FROM lots WHERE id IN"),
        ),
        "industries" | "categories" => (CatalogChanged, Row),
        "suppliers" => (SupplierChanged, Row),
        "supplier_debt_ledger" => (
            SupplierChanged,
            Query("SELECT id, supplier_id FROM supplier_debt_ledger WHERE id IN"),
        ),
        "purchase_orders" | "purchase_returns" => (PurchaseChanged, Row),
        "purchase_order_lines" => (
            PurchaseChanged,
            Query("SELECT id, order_id FROM purchase_order_lines WHERE id IN"),
        ),
        "purchase_return_lines" => (
            PurchaseChanged,
            Query("SELECT id, return_id FROM purchase_return_lines WHERE id IN"),
        ),
        "stocktakes" => (StocktakeChanged, Row),
        "stocktake_lines" => (
            StocktakeChanged,
            Query("SELECT id, stocktake_id FROM stocktake_lines WHERE id IN"),
        ),
        "invoices" => (InvoiceChanged, Row),
        "invoice_lines" => (
            InvoiceChanged,
            Query("SELECT id, invoice_id FROM invoice_lines WHERE id IN"),
        ),
        "invoice_line_lots" => (
            InvoiceChanged,
            Query(
                "SELECT ill.id, il.invoice_id FROM invoice_line_lots ill \
                 JOIN invoice_lines il ON il.id = ill.line_id WHERE ill.id IN",
            ),
        ),
        "sale_returns" => (SaleReturnChanged, Row),
        "sale_return_lines" => (
            SaleReturnChanged,
            Query("SELECT id, return_id FROM sale_return_lines WHERE id IN"),
        ),
        "customers" => (CustomerChanged, Row),
        "customer_debt_ledger" => (
            CustomerChanged,
            Query("SELECT id, customer_id FROM customer_debt_ledger WHERE id IN"),
        ),
        "shifts" => (ShiftChanged, Row),
        "cash_entries" => (CashChanged, Row),
        "settings" => (
            SettingsChanged,
            Query("SELECT id, key FROM settings WHERE id IN"),
        ),
        "users" | "roles" | "role_permissions" => (UserChanged, Row),
        "devices" => (DeviceChanged, Row),
        _ => return None,
    })
}

/// Thiết bị đã bị thu hồi trong số các id (dùng cho `device.revoked`).
const REVOKED_DEVICES: &str = "SELECT id, id FROM devices WHERE revoked_at IS NOT NULL AND id IN";

/// Loại sự kiện chính của bảng đồng bộ `table`; `None` với bảng cục bộ, bảng lạ và
/// [`IGNORED_TABLES`].
pub fn table_kind(table: &str) -> Option<EventKind> {
    table_rule(table).map(|(k, _)| k)
}

/// Một dòng `change_log` đọc sau commit.
#[derive(Debug, Clone)]
pub(crate) struct ChangeRow {
    pub seq: i64,
    pub table: String,
    pub row_id: String,
    pub op: String,
    pub changed_fields: Option<String>,
}

impl ChangeRow {
    fn field_changed(&self, field: &str) -> bool {
        self.changed_fields.as_deref().is_some_and(|json| {
            serde_json::from_str::<Vec<String>>(json).is_ok_and(|f| f.iter().any(|c| c == field))
        })
    }
}

/// Các dòng `change_log` có `seq > after`, theo thứ tự `seq` (một truy vấn theo khoá chính).
pub(crate) fn read_since(conn: &Connection, after: i64) -> Result<Vec<ChangeRow>, CoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT seq, table_name, row_id, op, changed_fields_json FROM change_log \
         WHERE seq > ?1 ORDER BY seq",
    )?;
    let rows = stmt
        .query_map([after], |r| {
            Ok(ChangeRow {
                seq: r.get(0)?,
                table: r.get(1)?,
                row_id: r.get(2)?,
                op: r.get(3)?,
                changed_fields: r.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Tra `(id dòng → id sự kiện)` bằng `sql` theo lô [`LOOKUP_BATCH`] id.
fn lookup(
    conn: &Connection,
    sql: &str,
    row_ids: &[String],
) -> Result<HashMap<String, String>, CoreError> {
    let mut out = HashMap::with_capacity(row_ids.len());
    for chunk in row_ids.chunks(LOOKUP_BATCH) {
        let placeholders = vec!["?"; chunk.len()].join(", ");
        let mut stmt = conn.prepare(&format!("{sql} ({placeholders})"))?;
        let mut rows = stmt.query(params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            out.insert(r.get(0)?, r.get(1)?);
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Group {
    ids: Vec<String>,
    seen: HashSet<String>,
    seq: i64,
}

impl Group {
    fn touch(&mut self, seq: i64) {
        self.seq = self.seq.max(seq);
    }

    fn add(&mut self, id: Option<&String>) {
        if let Some(id) = id
            && self.seen.insert(id.clone())
        {
            self.ids.push(id.clone());
        }
    }
}

/// Dịch các dòng `change_log` của **một** lần ghi thành sự kiện, gộp theo loại (hợp `ids`,
/// bỏ trùng). `origin` là thiết bị của actor đã ghi; `id_limit` là số id tối đa mỗi sự kiện.
pub(crate) fn describe(
    conn: &Connection,
    rows: &[ChangeRow],
    origin: &str,
    id_limit: usize,
) -> Result<Vec<DomainEvent>, CoreError> {
    let skip_lookup = rows.len() > MAX_LOOKUP_ROWS;
    let price_changed = |r: &ChangeRow| {
        r.table == "product_units" && (r.op == "insert" || r.field_changed("sale_price"))
    };
    let revoke_candidate = |r: &ChangeRow| r.table == "devices" && r.field_changed("revoked_at");

    // Bước 1: gom id dòng cần tra theo truy vấn (mỗi bảng một truy vấn theo lô).
    let mut pending: HashMap<&'static str, Vec<String>> = HashMap::new();
    if !skip_lookup {
        for r in rows {
            if let Some((_, IdSource::Query(sql))) = table_rule(&r.table) {
                pending.entry(sql).or_default().push(r.row_id.clone());
            }
            if revoke_candidate(r) {
                pending
                    .entry(REVOKED_DEVICES)
                    .or_default()
                    .push(r.row_id.clone());
            }
        }
    }
    let mut resolved: HashMap<&'static str, HashMap<String, String>> = HashMap::new();
    for (sql, ids) in &pending {
        resolved.insert(*sql, lookup(conn, sql, ids)?);
    }

    // Bước 2: gộp theo loại, giữ thứ tự id theo `seq`.
    let mut groups: BTreeMap<EventKind, Group> = BTreeMap::new();
    for r in rows {
        let Some((kind, source)) = table_rule(&r.table) else {
            continue;
        };
        let id = match source {
            IdSource::Row => Some(&r.row_id),
            IdSource::Query(sql) => resolved.get(sql).and_then(|m| m.get(&r.row_id)),
        };
        let g = groups.entry(kind).or_default();
        g.touch(r.seq);
        g.add(id);
        if price_changed(r) {
            let g = groups.entry(EventKind::PriceChanged).or_default();
            g.touch(r.seq);
            g.add(id);
        }
        if revoke_candidate(r) {
            let revoked = resolved.get(REVOKED_DEVICES).and_then(|m| m.get(&r.row_id));
            // Không tra (lần ghi quá lớn) thì báo cả loại; tra được thì chỉ thiết bị còn bị thu hồi.
            if skip_lookup || revoked.is_some() {
                let g = groups.entry(EventKind::DeviceRevoked).or_default();
                g.touch(r.seq);
                g.add(revoked);
            }
        }
    }

    Ok(groups
        .into_iter()
        .map(|(kind, g)| {
            // Không có id nào (bỏ tra, hoặc dòng cha không còn) cũng là "làm mới cả loại".
            let truncated = skip_lookup || g.ids.is_empty() || g.ids.len() > id_limit;
            DomainEvent {
                kind,
                ids: if truncated { Vec::new() } else { g.ids },
                truncated,
                seq: g.seq,
                origin_device_id: origin.to_string(),
            }
        })
        .collect())
}
