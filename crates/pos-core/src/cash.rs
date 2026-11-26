//! Sổ quỹ: phiếu thu (`PT`) và phiếu chi (`PC`). Chỉ các chứng từ khác ghi vào đây
//! (nhập hàng, trả NCC, trả nợ NCC); chưa có API công khai.

use serde::{Deserialize, Serialize};

use crate::db::{WriteCtx, next_code};
use crate::error::CoreError;
use crate::ids::new_id;

const MAX_MONEY: i64 = 1_000_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CashKind {
    Receipt,
    Payment,
}

impl CashKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            CashKind::Receipt => "receipt",
            CashKind::Payment => "payment",
        }
    }

    fn prefix(&self) -> &'static str {
        match self {
            CashKind::Receipt => "PT",
            CashKind::Payment => "PC",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayMethod {
    Cash,
    Transfer,
}

impl PayMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            PayMethod::Cash => "cash",
            PayMethod::Transfer => "transfer",
        }
    }

    pub fn parse(s: &str) -> Option<PayMethod> {
        match s {
            "cash" => Some(PayMethod::Cash),
            "transfer" => Some(PayMethod::Transfer),
            _ => None,
        }
    }
}

/// `category` ∈ `purchase`, `supplier_payment`, `purchase_return`.
#[derive(Debug, Clone)]
pub struct NewCashEntry<'a> {
    pub kind: CashKind,
    pub method: PayMethod,
    pub amount: i64,
    pub category: &'a str,
    pub ref_type: Option<&'a str>,
    pub ref_id: Option<&'a str>,
    pub partner_type: Option<&'a str>,
    pub partner_id: Option<&'a str>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashEntry {
    pub id: String,
    pub code: String,
    pub kind: CashKind,
    pub method: PayMethod,
    pub amount: i64,
    pub category: String,
    /// `YYYY-MM-DD` theo giờ máy.
    pub entry_date: String,
}

/// Ghi một phiếu thu / chi vào quỹ cửa hàng trong transaction hiện tại.
pub(crate) fn record(ctx: &WriteCtx, e: NewCashEntry) -> Result<CashEntry, CoreError> {
    if !(0..=MAX_MONEY).contains(&e.amount) {
        return Err(CoreError::validation(
            "amount",
            "số tiền phải trong khoảng 0 đến 1.000.000.000.000",
        ));
    }
    let id = new_id();
    let code = next_code(ctx, e.kind.prefix())?;
    let entry_date = chrono::Local::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string();
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO cash_entries(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, code, kind, method, amount, category, ref_type, ref_id, \
         partner_type, partner_id, note, entry_date) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        rusqlite::params![
            id,
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            code,
            e.kind.as_str(),
            e.method.as_str(),
            e.amount,
            e.category,
            e.ref_type,
            e.ref_id,
            e.partner_type,
            e.partner_id,
            e.note,
            entry_date
        ],
    )?;
    Ok(CashEntry {
        id,
        code,
        kind: e.kind,
        method: e.method,
        amount: e.amount,
        category: e.category.to_string(),
        entry_date,
    })
}
