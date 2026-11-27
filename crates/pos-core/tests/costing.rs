use std::collections::BTreeSet;

use pos_core::db::Db;
use pos_core::inventory::costing::{
    CostState, issue, receive, restore_out, reverse_in, round_div, unit_cost,
};

fn st(qty_milli: i64, value: i64, last_unit_cost: i64) -> CostState {
    CostState {
        qty_milli,
        value,
        last_unit_cost,
    }
}

#[test]
fn average_cost_simple() {
    // 24 chai, 240000 đ.
    let (s, adj) = receive(CostState::default(), 24_000, 240_000);
    assert_eq!(adj, 0);
    assert_eq!(s, st(24_000, 240_000, 10_000));
    assert_eq!(unit_cost(s), 10_000);
    let (s, cost) = issue(s, 6_000);
    assert_eq!(cost, 60_000);
    assert_eq!(s, st(18_000, 180_000, 10_000));
}

#[test]
fn rounding_half_away_from_zero() {
    let (s, _) = receive(CostState::default(), 3_000, 100_000);
    let (s, c1) = issue(s, 1_000);
    assert_eq!(c1, 33_333);
    let (s, c2) = issue(s, 1_000);
    assert_eq!(c2, 33_334); // 66667 / 2 = 33333,5 -> làm tròn ra xa số 0
    let (s, c3) = issue(s, 1_000);
    assert_eq!(c3, 33_333);
    assert_eq!(s.qty_milli, 0);
    assert_eq!(s.value, 0);
    assert_eq!(c1 + c2 + c3, 100_000);

    assert_eq!(round_div(5, 2), 3);
    assert_eq!(round_div(-5, 2), -3);
    assert_eq!(round_div(4, 3), 1);
    assert_eq!(round_div(-4, 3), -1);
    assert_eq!(round_div(0, 7), 0);
}

#[test]
fn issue_beyond_stock_uses_last_unit_cost() {
    let (s, cost) = issue(st(1_000, 10_000, 10_000), 3_000);
    assert_eq!(cost, 30_000); // 10000 (tồn) + 2 đv * 10000
    assert_eq!(s.qty_milli, -2_000);
    assert_eq!(s.value, -20_000);
    assert_eq!(s.last_unit_cost, 10_000);
}

#[test]
fn issue_from_empty_or_negative_stock_uses_last_unit_cost_only() {
    let (s, cost) = issue(st(0, 0, 7_000), 2_000);
    assert_eq!(cost, 14_000);
    assert_eq!(s, st(-2_000, -14_000, 7_000));
    let (s, cost) = issue(s, 1_000);
    assert_eq!(cost, 7_000);
    assert_eq!(s, st(-3_000, -21_000, 7_000));
}

#[test]
fn receive_into_negative_absorbs_deficit() {
    let (s, adj) = receive(st(-2_000, -20_000, 10_000), 5_000, 60_000);
    assert_eq!(adj, 0);
    assert_eq!(s.qty_milli, 3_000);
    assert_eq!(s.value, 40_000);
    assert_eq!(s.last_unit_cost, 12_000);
}

#[test]
fn receive_into_negative_cheaper_never_leaves_negative_value() {
    let (s, adj) = receive(st(-2_000, -20_000, 10_000), 2_000, 4_000);
    assert_eq!(s.qty_milli, 0);
    assert_eq!(s.value, 0);
    assert_eq!(adj, 16_000);
    assert_eq!(s.last_unit_cost, 2_000);
}

#[test]
fn zero_qty_means_zero_value() {
    let (s, _) = receive(CostState::default(), 7_000, 12_345);
    let (s, cost) = issue(s, 7_000);
    assert_eq!(cost, 12_345);
    assert_eq!(s.qty_milli, 0);
    assert_eq!(s.value, 0);
    assert_eq!(unit_cost(s), s.last_unit_cost);
}

/// xorshift64 với seed cố định, đủ cho property test xác định.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % ((hi - lo + 1) as u64)) as i64
    }
}

#[test]
fn conservation_property_1000_random_ops() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut s = CostState::default();
    let (mut sum_in, mut sum_adjust, mut sum_cost) = (0i128, 0i128, 0i128);
    let mut went_negative = false;
    for i in 0..1000 {
        if rng.next().is_multiple_of(2) {
            let q = rng.range(1, 5_000);
            let amount = rng.range(0, 100_000);
            let (ns, adj) = receive(s, q, amount);
            s = ns;
            sum_in += amount as i128;
            sum_adjust += adj as i128;
        } else {
            let q = rng.range(1, 6_000);
            let (ns, cost) = issue(s, q);
            s = ns;
            sum_cost += cost as i128;
        }
        went_negative |= s.qty_milli < 0;
        assert_eq!(
            sum_in + sum_adjust,
            sum_cost + s.value as i128,
            "bảo toàn giá trị sau thao tác {i}"
        );
        if s.qty_milli >= 0 {
            assert!(s.value >= 0, "value âm khi tồn >= 0 ở thao tác {i}: {s:?}");
        }
        if s.qty_milli == 0 {
            assert_eq!(s.value, 0, "tồn 0 mà value != 0 ở thao tác {i}");
        }
    }
    assert!(went_negative, "kịch bản ngẫu nhiên phải có lúc tồn âm");
}

const COMMON: [&str; 7] = [
    "id",
    "store_id",
    "created_at",
    "updated_at",
    "deleted_at",
    "row_version",
    "updated_by_device",
];

#[test]
fn migration_3_creates_inventory_tables_with_sync_columns() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(db.schema_version(), 6);
    let triggers: BTreeSet<String> = {
        let mut stmt = db
            .conn()
            .prepare("SELECT name FROM sqlite_master WHERE type='trigger'")
            .unwrap();
        stmt.query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    for t in [
        "lots",
        "stock_ledger",
        "stock_lots",
        "product_cost",
        "purchase_orders",
        "purchase_order_lines",
        "purchase_returns",
        "purchase_return_lines",
        "stocktakes",
        "stocktake_lines",
        "supplier_debt_ledger",
        "cash_entries",
    ] {
        let cols: BTreeSet<String> = {
            let mut stmt = db
                .conn()
                .prepare(&format!("PRAGMA table_info({t})"))
                .unwrap();
            stmt.query_map([], |r| r.get::<_, String>(1))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        assert!(!cols.is_empty(), "thiếu bảng {t}");
        for c in COMMON {
            assert!(cols.contains(c), "bảng {t} thiếu cột {c}");
        }
        assert!(
            triggers.contains(&format!("{t}_cl_ins")),
            "{t} thiếu trigger insert"
        );
        assert!(
            triggers.contains(&format!("{t}_cl_upd")),
            "{t} thiếu trigger update"
        );
    }
}

#[test]
fn receive_into_negative_with_small_amount_adjusts_value_to_zero() {
    let (s, adj) = receive(st(-2_000, -20_000, 10_000), 5_000, 1_000);
    assert_eq!(adj, 19_000);
    assert_eq!(s.qty_milli, 3_000);
    assert_eq!(s.value, 0);
}

#[test]
fn receive_into_negative_to_exact_zero_qty_with_large_amount_adjusts_negative() {
    let (s, adj) = receive(st(-2_000, -20_000, 10_000), 2_000, 30_000);
    assert_eq!(adj, -10_000);
    assert_eq!(s.qty_milli, 0);
    assert_eq!(s.value, 0);
}

#[test]
fn reverse_in_removes_exact_original_value_not_average() {
    // Hai lần nhập 100 và 120 (tổng 220 / 48): đảo lần nhập đầu trừ đúng 100.
    let (s, adj) = reverse_in(st(48_000, 220_000, 5_000), 24_000, 100_000);
    assert_eq!((s.qty_milli, s.value, adj), (24_000, 120_000, 0));
    assert_eq!(s.last_unit_cost, 5_000);
}

#[test]
fn reverse_in_to_zero_qty_and_negative_value_are_normalized() {
    // Về đúng 0 tồn mà giá trị còn dư (đã làm tròn khi xuất): đưa về 0.
    let (s, adj) = reverse_in(st(24_000, 100_001, 0), 24_000, 100_000);
    assert_eq!((s.qty_milli, s.value, adj), (0, 0, -1));
    // Còn tồn nhưng giá trị gốc lớn hơn giá trị còn lại: không để âm.
    let (s, adj) = reverse_in(st(10_000, 40_000, 0), 5_000, 50_000);
    assert_eq!((s.qty_milli, s.value, adj), (5_000, 0, 10_000));
}

#[test]
fn restore_out_adds_back_and_keeps_last_unit_cost() {
    let (s, adj) = restore_out(st(18_000, 180_000, 15_000), 6_000, 60_000);
    assert_eq!(
        (s.qty_milli, s.value, s.last_unit_cost, adj),
        (24_000, 240_000, 15_000, 0)
    );
}

#[test]
fn restore_out_normalizes_negative_value_and_zero_qty() {
    // Tồn âm được bù về đúng 0 mà giá trị vẫn lệch: đưa về 0.
    let (s, adj) = restore_out(st(-6_000, -50_000, 7_000), 6_000, 60_000);
    assert_eq!((s.qty_milli, s.value, adj), (0, 0, -10_000));
    // Còn tồn >= 0 mà giá trị âm: không để âm.
    let (s, adj) = restore_out(st(-2_000, -90_000, 7_000), 5_000, 60_000);
    assert_eq!((s.qty_milli, s.value, adj), (3_000, 0, 30_000));
}
