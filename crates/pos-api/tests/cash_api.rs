mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

#[tokio::test]
async fn shift_and_cash_book_over_http() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;

    let (status, body) = app
        .call(Method::GET, "/api/v1/shifts/current", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, serde_json::Value::Null);

    let (status, shift) = app
        .call(
            Method::POST,
            "/api/v1/shifts",
            Some(json!({"opening_cash": 500000, "note": "Ca sáng"})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{shift}");
    let id = shift["id"].as_str().unwrap().to_string();
    assert_eq!(shift["opening_cash"], 500000);
    assert_eq!(shift["closed_at"], serde_json::Value::Null);
    assert_eq!(shift["totals"]["expected_cash"], 500000);

    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/shifts",
            Some(json!({"opening_cash": 0})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "shift");

    let (status, body) = app
        .call(Method::GET, "/api/v1/shifts/current", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["id"], id.as_str());

    // Thu ngân không lập phiếu tay được.
    let entry_id = pos_core::ids::new_id();
    let manual = json!({"id": entry_id, "kind": "receipt", "method": "cash", "amount": 200000,
                        "source": "shift", "note": "Thu tiền thối"});
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/cash-entries",
            Some(manual.clone()),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["details"]["permission"], "cash.entry");

    let (status, entry) = app
        .call(
            Method::POST,
            "/api/v1/cash-entries",
            Some(manual.clone()),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{entry}");
    assert_eq!(entry["id"], entry_id.as_str());
    assert_eq!(entry["replayed"], false);
    assert_eq!(entry["shift_id"], id.as_str());
    assert_eq!(entry["category"], "other_receipt");
    assert!(entry["code"].as_str().unwrap().starts_with("PT"));
    // Gửi lại cùng id (vd. sau lỗi mạng): 200, phiếu cũ, không ghi thêm.
    let (status, again) = app
        .call(
            Method::POST,
            "/api/v1/cash-entries",
            Some(manual),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["replayed"], true);
    assert_eq!(again["code"], entry["code"]);

    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/cash-entries",
            Some(json!({"kind": "refund", "method": "cash", "amount": 1,
                        "source": "store_fund", "note": "x"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "kind");

    // Thu ngân xem được sổ ca của két mình, không xem được toàn bộ.
    let (status, body) = app
        .call(
            Method::GET,
            &format!("/api/v1/cash-entries?fund=shift&shift_id={id}"),
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    assert_eq!(body["totals"]["receipts_cash"], 200000);
    // Thiếu `cash.view_all_shifts`: không có số dư quỹ cửa hàng.
    assert!(body.get("store_fund_cash_balance").is_none(), "{body}");
    let (status, body) = app
        .call(Method::GET, "/api/v1/cash-entries", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = app
        .call(
            Method::GET,
            "/api/v1/cash-entries?fund=shift",
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "shift_id");

    let (status, closed) = app
        .call(
            Method::POST,
            &format!("/api/v1/shifts/{id}/close"),
            Some(json!({"counted_cash": 690000, "handed_to_store_fund": 600000})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{closed}");
    assert_eq!(closed["expected_cash"], 700000);
    assert_eq!(closed["diff"], -10000);
    assert_eq!(closed["note"], "Ca sáng");

    let (status, body) = app
        .call(
            Method::POST,
            &format!("/api/v1/shifts/{id}/close"),
            Some(json!({"counted_cash": 0})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "status");

    let (status, book) = app
        .call(
            Method::GET,
            "/api/v1/cash-entries?fund=store",
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{book}");
    let items = book["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["category"], "fund_transfer");
    assert_eq!(items[0]["kind"], "receipt");
    assert_eq!(items[0]["shift_id"], serde_json::Value::Null);
    assert_eq!(book["store_fund_cash_balance"], 600000);
    // Tất cả quỹ: tiền nộp quỹ lúc chốt ca (PC của ca + PT của quỹ) không tính vào tổng.
    let (status, all) = app
        .call(Method::GET, "/api/v1/cash-entries", None, Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{all}");
    assert_eq!(all["items"].as_array().unwrap().len(), 3);
    assert_eq!(all["totals"]["receipts_cash"], 200000);
    assert_eq!(all["totals"]["payments_cash"], 0);

    let (status, page) = app
        .call(Method::GET, "/api/v1/shifts", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    let (status, one) = app
        .call(
            Method::GET,
            &format!("/api/v1/shifts/{id}"),
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{one}");
    assert_eq!(one["handed_to_store_fund"], 600000);
}

/// JSON của `GET /shifts/{id}/summary` (ca còn mở và đã chốt, có phiếu quỹ) đọc thẳng được thành
/// `pos_print::ShiftCloseData` và ghi ra lại đúng JSON; phiếu in được ở cả hai khổ.
#[tokio::test]
async fn shift_summary_json_reads_into_shift_close_data() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let (status, shift) = app
        .call(
            Method::POST,
            "/api/v1/shifts",
            Some(json!({"opening_cash": 500000, "note": "Ca sáng"})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{shift}");
    let id = shift["id"].as_str().unwrap().to_string();
    for (kind, amount) in [("receipt", 200000), ("payment", 50000)] {
        let (status, body) = app
            .call(
                Method::POST,
                "/api/v1/cash-entries",
                Some(json!({"kind": kind, "method": "cash", "amount": amount,
                            "source": "shift", "note": "Phiếu thử"})),
                Some(&chu),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let path = format!("/api/v1/shifts/{id}/summary");

    let check = |summary: &serde_json::Value| {
        let data: pos_print::ShiftCloseData =
            serde_json::from_value(summary.clone()).expect("ShiftCloseData");
        assert_eq!(&serde_json::to_value(&data).unwrap(), summary);
        for paper in [pos_print::Paper::Mm58, pos_print::Paper::Mm80] {
            let img = pos_print::render_shift_close(&data, paper);
            assert_eq!(img.width(), paper.dots());
        }
        data
    };

    let (status, open) = app.call(Method::GET, &path, None, Some(&ngan)).await;
    assert_eq!(status, StatusCode::OK, "{open}");
    let data = check(&open);
    assert!(!data.closed());
    assert_eq!(data.cash_lines.len(), 2, "{open}");
    assert_eq!(data.shift.totals.expected_cash, 650000);

    let (status, _) = app
        .call(
            Method::POST,
            &format!("/api/v1/shifts/{id}/close"),
            Some(json!({"counted_cash": 640000, "handed_to_store_fund": 600000})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, closed) = app.call(Method::GET, &path, None, Some(&ngan)).await;
    assert_eq!(status, StatusCode::OK, "{closed}");
    let data = check(&closed);
    assert!(data.closed());
    assert_eq!(data.shift.diff, Some(-10000));
    assert_eq!(data.shift.handed_to_store_fund, 600000);
    // Phiếu nộp quỹ lúc chốt không nằm trong các dòng quỹ của ca.
    assert_eq!(data.cash_lines.len(), 2, "{closed}");
}
