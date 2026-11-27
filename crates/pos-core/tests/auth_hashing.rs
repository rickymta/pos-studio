//! Test dùng bộ đếm `hash_calls_for_test` (dùng chung cả tiến trình): để riêng một file để không
//! có test khác băm song song trong cùng tiến trình.

use pos_core::auth::password::hash_calls_for_test;
use pos_core::auth::users::{self, NewUserHashed};
use pos_core::error::CoreError;
use pos_core::testing::{actor_for, seeded_db};

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

#[test]
fn hashed_variants_validate_before_hashing() {
    let (mut db, ids) = seeded_db();
    let before = hash_calls_for_test();
    for bad in ["ngan", "1234567"] {
        let e = users::hash_password(bad).unwrap_err();
        assert_eq!(field_of(&e), Some("password"), "{bad}");
    }
    let e = users::hash_password(&"a".repeat(129)).unwrap_err();
    assert_eq!(field_of(&e), Some("password"));
    for bad in ["12a4", "123", "1234567"] {
        let e = users::hash_pin(bad).unwrap_err();
        assert_eq!(field_of(&e), Some("pin"), "{bad}");
    }
    assert_eq!(hash_calls_for_test(), before);

    // Hợp lệ: băm đúng một lần mỗi chuỗi, và bản `_hashed` dùng được kết quả.
    let password = users::hash_password("matkhau789").unwrap();
    let pin = users::hash_pin("2468").unwrap();
    assert_eq!(hash_calls_for_test(), before + 2);
    let owner = actor_for(&db, &ids.owner_user_id);
    let user = users::create_user_hashed(
        &mut db,
        &owner,
        NewUserHashed {
            username: "ban_hang".into(),
            display_name: "Bán hàng".into(),
            password,
            role_id: ids.cashier_role_id.clone(),
            pin: Some(pin),
        },
    )
    .unwrap();
    assert!(user.has_pin);
    assert_eq!(hash_calls_for_test(), before + 2);
    // Bản `_hashed` vẫn kiểm tra quyền và các trường khác.
    let cashier = actor_for(&db, &ids.cashier_user_id);
    let e = users::set_password_hashed(
        &mut db,
        &cashier,
        &user.id,
        users::hash_password("matkhau000").unwrap(),
    )
    .unwrap_err();
    assert_eq!(e.code(), "PERMISSION_DENIED");
    let e = users::create_user_hashed(
        &mut db,
        &owner,
        NewUserHashed {
            username: "A".into(),
            display_name: "X".into(),
            password: users::hash_password("matkhau111").unwrap(),
            role_id: ids.cashier_role_id.clone(),
            pin: None,
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("username"));
    let info = users::set_pin_hashed(&mut db, &owner, &user.id, None).unwrap();
    assert!(!info.has_pin);
}
