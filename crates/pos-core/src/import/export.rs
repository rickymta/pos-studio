//! Xuất hàng hoá ra Excel theo đúng mẫu nhập (sheet `DanhMuc`, `HangHoa`, `DonVi`).

use std::collections::{BTreeMap, HashMap};

use super::template::{Cv, S_DANH_MUC, S_DON_VI, S_HANG_HOA, write_workbook};
use crate::auth::{Actor, Permission};
use crate::catalog::products::{self, Product};
use crate::db::Db;
use crate::error::CoreError;

fn milli_cell(milli: i64) -> Cv {
    if milli % 1000 == 0 {
        Cv::Int(milli / 1000)
    } else {
        Cv::Num(milli as f64 / 1000.0)
    }
}

struct Category {
    industry: String,
    parent: Option<String>,
    name: String,
}

/// Xuất toàn bộ hàng hoá (kể cả hàng ngừng kinh doanh). Cần `product.view`; cột `Giá nhập`
/// để trống khi thiếu `product.view_cost`. File xuất nhập lại được vào CSDL trống.
pub fn export_products_xlsx(db: &Db, actor: &Actor) -> Result<Vec<u8>, CoreError> {
    actor.require(Permission::ProductView)?;
    let view_cost = actor.permissions.contains(&Permission::ProductViewCost);
    let conn = db.conn();

    // Ngành và danh mục: cha luôn đứng trước con để nhập lại không phải đoán.
    let industries: Vec<(String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, name FROM industries WHERE deleted_at IS NULL ORDER BY sort, name, id",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?
    };
    let raw: Vec<(String, String, Option<String>, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, industry_id, parent_id, name FROM categories \
             WHERE deleted_at IS NULL ORDER BY sort, name, id",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?
    };
    let names: HashMap<&str, &str> = raw.iter().map(|c| (c.0.as_str(), c.3.as_str())).collect();
    let industry_name: HashMap<&str, &str> = industries
        .iter()
        .map(|(id, n)| (id.as_str(), n.as_str()))
        .collect();
    let depth = |id: &str| -> usize {
        let mut d = 0;
        let mut cur = raw.iter().find(|c| c.0 == id).and_then(|c| c.2.as_deref());
        while let Some(p) = cur {
            d += 1;
            if d > 64 {
                break;
            }
            cur = raw.iter().find(|c| c.0 == p).and_then(|c| c.2.as_deref());
        }
        d
    };
    let mut ordered: Vec<&(String, String, Option<String>, String)> = raw.iter().collect();
    ordered.sort_by_key(|c| depth(&c.0));
    let mut by_industry: HashMap<&str, Vec<Category>> = HashMap::new();
    for c in &ordered {
        by_industry.entry(c.1.as_str()).or_default().push(Category {
            industry: industry_name
                .get(c.1.as_str())
                .copied()
                .unwrap_or("")
                .to_string(),
            parent: c
                .2
                .as_deref()
                .and_then(|p| names.get(p))
                .map(|s| s.to_string()),
            name: c.3.clone(),
        });
    }
    let mut category_rows = Vec::new();
    for (id, name) in &industries {
        match by_industry.get(id.as_str()) {
            None => category_rows.push(vec![Cv::text(name.as_str())]),
            Some(list) => {
                for c in list {
                    category_rows.push(vec![
                        Cv::text(c.industry.as_str()),
                        c.parent.as_deref().map_or(Cv::Empty, Cv::text),
                        Cv::text(c.name.as_str()),
                    ]);
                }
            }
        }
    }

    // Đường dẫn "Cha > Con" của danh mục (chỉ tên khi là danh mục gốc), để nhập lại không mơ hồ.
    let path_of = |id: &str| -> String {
        let mut parts: Vec<&str> = Vec::new();
        let mut cur = raw.iter().find(|c| c.0 == id);
        while let Some(c) = cur {
            parts.push(c.3.as_str());
            if parts.len() > 64 {
                break;
            }
            cur = c.2.as_deref().and_then(|p| raw.iter().find(|x| x.0 == p));
        }
        parts.reverse();
        parts.join(" > ")
    };

    // Danh mục của từng hàng: (ngành, danh mục).
    let category_of: HashMap<String, (String, String)> = raw
        .iter()
        .map(|c| {
            (
                c.0.clone(),
                (
                    industry_name
                        .get(c.1.as_str())
                        .copied()
                        .unwrap_or("")
                        .to_string(),
                    path_of(&c.0),
                ),
            )
        })
        .collect();

    let ids: Vec<String> = {
        let mut stmt =
            conn.prepare("SELECT id FROM products WHERE deleted_at IS NULL ORDER BY sku, id")?;
        stmt.query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    let mut product_rows = Vec::with_capacity(ids.len());
    let mut unit_rows = Vec::new();
    for id in &ids {
        let p: Product = products::get(db, actor, id)?;
        let (industry, category) = p
            .category_id
            .as_ref()
            .and_then(|c| category_of.get(c))
            .cloned()
            .unwrap_or_default();
        let cost = |v: i64| if view_cost { Cv::Int(v) } else { Cv::Empty };
        let Some(base) = p.units.iter().find(|u| u.factor_milli == 1000) else {
            continue;
        };
        product_rows.push(vec![
            Cv::text(p.sku.as_str()),
            Cv::text(p.name.as_str()),
            Cv::text(industry),
            Cv::text(category),
            p.brand.as_deref().map_or(Cv::Empty, Cv::text),
            Cv::text(p.base_unit.as_str()),
            Cv::text(base.barcodes.join(";")),
            Cv::Int(base.sale_price),
            cost(base.last_purchase_price),
            Cv::flag(p.track_lot),
            Cv::flag(p.is_weighed),
            p.scale_plu.as_deref().map_or(Cv::Empty, Cv::text),
            if p.min_stock_milli == 0 {
                Cv::Empty
            } else {
                milli_cell(p.min_stock_milli)
            },
            Cv::text(p.description.as_str()),
            Cv::flag(p.active),
        ]);
        for u in p.units.iter().filter(|u| u.factor_milli != 1000) {
            unit_rows.push(vec![
                Cv::text(p.sku.as_str()),
                Cv::text(u.name.as_str()),
                milli_cell(u.factor_milli),
                Cv::Int(u.sale_price),
                cost(u.last_purchase_price),
                Cv::flag(u.for_sale),
                Cv::flag(u.for_purchase),
                Cv::flag(u.is_default_sale),
                Cv::flag(u.is_default_purchase),
                Cv::text(u.barcodes.join(";")),
            ]);
        }
    }

    let mut sheets: BTreeMap<&str, Vec<Vec<Cv>>> = BTreeMap::new();
    sheets.insert(S_DANH_MUC, category_rows);
    sheets.insert(S_HANG_HOA, product_rows);
    sheets.insert(S_DON_VI, unit_rows);
    Ok(write_workbook(&sheets))
}
