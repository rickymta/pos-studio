use pos_core::error::CoreError;
use pos_core::sales::settings::{
    self, ReceiptSettings, SalesSettings, ScaleSettings, ScaleValueKind, VietQrSettings,
};
use pos_core::testing::{actor_for, seeded_db};

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

fn vietqr() -> VietQrSettings {
    VietQrSettings {
        bank_bin: "970436".into(),
        account_no: "0123456789".into(),
        account_name: "NGUYEN VAN A".into(),
    }
}

#[test]
fn role_without_discount_permission_has_zero_cap() {
    let (db, ids) = seeded_db();
    assert_eq!(
        actor_for(&db, &ids.warehouse_user_id).discount_max_pct,
        Some(0)
    );
    assert_eq!(
        actor_for(&db, &ids.cashier_user_id).discount_max_pct,
        Some(10)
    );
    assert_eq!(
        actor_for(&db, &ids.owner_user_id).discount_max_pct,
        Some(100)
    );
}

#[test]
fn sales_settings_defaults_validation_audit() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let cashier = actor_for(&db, &ids.cashier_user_id);

    let d = settings::get(&db);
    assert_eq!(d, SalesSettings::default());
    assert!(d.allow_sell_beyond_stock);
    assert_eq!(
        d.scale,
        ScaleSettings {
            enabled: true,
            prefixes: (20..=29).map(|n| n.to_string()).collect(),
            plu_len: 5,
            value_kind: ScaleValueKind::Weight,
            value_decimals: 3,
        }
    );
    assert_eq!(d.vietqr, None);
    assert_eq!(
        d.receipt,
        ReceiptSettings {
            footer: String::new(),
            show_barcode: true,
            show_transfer_qr: false,
        }
    );

    let with = |f: &dyn Fn(&mut SalesSettings)| {
        let mut s = SalesSettings::default();
        f(&mut s);
        s
    };
    let cases: Vec<(SalesSettings, &str)> = vec![
        (with(&|s| s.scale.plu_len = 7), "scale.plu_len"),
        (with(&|s| s.scale.plu_len = 3), "scale.plu_len"),
        (
            with(&|s| s.scale.prefixes = vec!["3".into()]),
            "scale.prefixes",
        ),
        (
            with(&|s| s.scale.prefixes = vec!["31".into()]),
            "scale.prefixes",
        ),
        (
            with(&|s| s.scale.prefixes = vec!["21".into(), "21".into()]),
            "scale.prefixes",
        ),
        (
            with(&|s| s.scale.value_decimals = 4),
            "scale.value_decimals",
        ),
        (
            with(&|s| {
                s.vietqr = Some(VietQrSettings {
                    bank_bin: "97043".into(),
                    ..vietqr()
                })
            }),
            "vietqr.bank_bin",
        ),
        (
            with(&|s| {
                s.vietqr = Some(VietQrSettings {
                    account_no: "01234567890123456789".into(),
                    ..vietqr()
                })
            }),
            "vietqr.account_no",
        ),
        (
            with(&|s| {
                s.vietqr = Some(VietQrSettings {
                    account_name: "NGUYỄN VĂN A".into(),
                    ..vietqr()
                })
            }),
            "vietqr.account_name",
        ),
        (
            with(&|s| s.receipt.footer = "x".repeat(201)),
            "receipt.footer",
        ),
    ];
    for (bad, field) in cases {
        let e = settings::update(&mut db, &owner, bad).unwrap_err();
        assert_eq!(field_of(&e), Some(field), "{e:?}");
    }

    let e = settings::update(&mut db, &cashier, SalesSettings::default()).unwrap_err();
    assert_eq!(
        e,
        CoreError::PermissionDenied {
            permission: "system.settings".into()
        }
    );

    let new = SalesSettings {
        allow_sell_beyond_stock: false,
        scale: ScaleSettings {
            enabled: true,
            prefixes: vec!["21".into(), "22".into()],
            plu_len: 4,
            value_kind: ScaleValueKind::Price,
            value_decimals: 0,
        },
        vietqr: Some(VietQrSettings {
            account_name: " nguyen  van a ".into(),
            ..vietqr()
        }),
        receipt: ReceiptSettings {
            footer: "Cảm ơn quý khách!".into(),
            show_barcode: false,
            show_transfer_qr: true,
        },
    };
    let saved = settings::update(&mut db, &owner, new.clone()).unwrap();
    assert_eq!(saved.vietqr.as_ref().unwrap().account_name, "NGUYEN VAN A");
    assert_eq!(settings::get(&db), saved);
    assert_eq!(saved.scale, new.scale);
    assert_eq!(saved.receipt, new.receipt);

    // Lần hai dùng UPDATE, không thêm dòng `settings`.
    settings::update(&mut db, &owner, SalesSettings::default()).unwrap();
    let rows: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key = 'sales' AND deleted_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1);
    let audits: Vec<(Option<String>, Option<String>)> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT before_json, after_json FROM audit_log \
                 WHERE action = 'settings.sales' ORDER BY created_at, rowid",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(audits.len(), 2);
    let before: serde_json::Value = serde_json::from_str(audits[0].0.as_deref().unwrap()).unwrap();
    let after: serde_json::Value = serde_json::from_str(audits[0].1.as_deref().unwrap()).unwrap();
    assert_eq!(before["allow_sell_beyond_stock"], true);
    assert_eq!(after["allow_sell_beyond_stock"], false);
    assert_eq!(after["vietqr"]["bank_bin"], "970436");
    assert_eq!(after["scale"]["value_kind"], "price");
}

#[test]
fn sales_settings_ignore_invalid_stored_sections() {
    let (db, _) = seeded_db();
    // Dòng `settings` hỏng một phần (ví dụ do phiên bản cũ ghi): phần hỏng lấy mặc định.
    db.conn()
        .execute(
            "INSERT INTO settings(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, key, value_json) VALUES ('x', 's', 't', 't', 'v', 'd', 'sales', ?1)",
            [r#"{"allow_sell_beyond_stock": false, "scale": {"plu_len": 9},
                "vietqr": {"bank_bin": "1"}, "receipt": {"footer": "Hẹn gặp lại"}}"#],
        )
        .unwrap();
    let s = settings::get(&db);
    assert!(!s.allow_sell_beyond_stock);
    assert_eq!(s.scale, ScaleSettings::default());
    assert_eq!(s.vietqr, None);
    assert_eq!(s.receipt.footer, "Hẹn gặp lại");
    assert!(s.receipt.show_barcode);
}

#[test]
fn new_error_codes_defined() {
    let e = CoreError::StockInsufficient {
        product_id: "p1".into(),
        product_name: "Sữa tươi".into(),
        available_milli: 7_000,
        requested_milli: 9_500,
    };
    assert_eq!(e.code(), "STOCK_INSUFFICIENT");
    assert_eq!(
        e.message(),
        "Hàng \"Sữa tươi\" không đủ tồn (còn 7, cần 9,5)."
    );
    let e = CoreError::LotExpired {
        product_id: "p1".into(),
        product_name: "Bánh mì".into(),
    };
    assert_eq!(e.code(), "LOT_EXPIRED");
    assert_eq!(e.message(), "Hàng \"Bánh mì\" chỉ còn lô đã hết hạn.");
}
