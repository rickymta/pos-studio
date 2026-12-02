//! mDNS `_posstudio._tcp` và địa chỉ LAN: test thuần cho TXT / tên instance / lọc IP; test
//! quảng bá → tìm thấy cần multicast thật nên `#[ignore]` (chạy tay trên máy dev đã mở tường lửa).

mod common;

use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use axum::http::{Method, StatusCode};
use pos_api::discovery::{
    Advert, SERVICE_TYPE, instance_name, is_lan_ipv4, lan_addresses, parse_resolved, txt_records,
};
use pos_api::{ServerConfig, serve};
use pos_core::testing::SEED_PASSWORD;
use serde_json::json;

use common::send;

fn advert(store_id: Option<&str>, name: Option<&str>) -> Advert {
    Advert {
        store_id: store_id.map(str::to_string),
        store_name: name.map(str::to_string),
        epoch: None,
        api_version: "1".into(),
        app_version: "0.1.0".into(),
        port: 47615,
    }
}

fn txt(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn txt_and_instance_name() {
    let id = "0190a5e0-7b3c-7000-8000-00003f2a9c1b";
    let a = advert(Some(id), Some("Tạp hoá Minh Anh"));
    assert_eq!(
        txt_records(&a),
        txt(&[
            ("store_id", id),
            ("store", "Tạp hoá Minh Anh"),
            ("api", "1"),
            ("app", "0.1.0"),
        ])
    );
    assert_eq!(instance_name(&a), "POS Studio 3f2a9c1b");
    assert!(instance_name(&a).is_ascii());
    assert_eq!(SERVICE_TYPE, "_posstudio._tcp.local.");

    // Tên 100 ký tự có dấu: cắt ≤ 60 byte, không vỡ ký tự.
    let long: String = "ệ".repeat(100);
    let recs = txt_records(&advert(Some(id), Some(&long)));
    let store = &recs.iter().find(|(k, _)| k == "store").unwrap().1;
    assert!(store.len() <= 60, "{} byte", store.len());
    assert!(store.len() >= 57);
    assert!(store.chars().all(|c| c == 'ệ'));

    // Chưa thiết lập: không có store_id / store.
    let none = advert(None, None);
    assert_eq!(txt_records(&none), txt(&[("api", "1"), ("app", "0.1.0")]));
    assert_eq!(instance_name(&none), "POS Studio (chua thiet lap)");
    assert!(instance_name(&none).is_ascii());
}

#[test]
fn txt_records_include_epoch() {
    let id = "0190a5e0-7b3c-7000-8000-00003f2a9c1b";
    let a = Advert {
        epoch: Some(3),
        ..advert(Some(id), Some("Tạp hoá"))
    };
    let records = txt_records(&a);
    assert!(
        records.contains(&("epoch".to_string(), "3".to_string())),
        "{records:?}"
    );
    let addrs: Vec<IpAddr> = vec!["192.168.1.10".parse().unwrap()];
    let s = parse_resolved(
        "POS Studio 3f2a9c1b._posstudio._tcp.local.",
        &records,
        &addrs,
        47615,
    )
    .unwrap();
    assert_eq!(s.epoch, Some(3));
    assert_eq!(s.store_id.as_deref(), Some(id));

    // Chưa thiết lập: không quảng bá kỷ nguyên (kể cả khi có giá trị).
    let none = Advert {
        epoch: Some(1),
        ..advert(None, None)
    };
    assert!(txt_records(&none).iter().all(|(k, _)| k != "epoch"));
    // Bản cũ không có `epoch` / giá trị hỏng → `None`.
    for recs in [
        txt(&[("store_id", "s1"), ("api", "1")]),
        txt(&[("store_id", "s1"), ("api", "1"), ("epoch", "x")]),
    ] {
        let s = parse_resolved("x._posstudio._tcp.local.", &recs, &addrs, 1).unwrap();
        assert_eq!(s.epoch, None);
    }
}

#[test]
fn parse_resolved_orders_ipv4_and_drops_link_local() {
    let addrs: Vec<IpAddr> = ["fe80::1", "169.254.1.2", "192.168.1.10", "10.0.0.5"]
        .iter()
        .map(|s| s.parse().unwrap())
        .collect();
    let records = txt(&[
        ("store_id", "s1"),
        ("store", "Tạp hoá"),
        ("api", "1"),
        ("app", "0.1.0"),
    ]);
    let s = parse_resolved(
        "POS Studio 3f2a9c1b._posstudio._tcp.local.",
        &records,
        &addrs,
        47615,
    )
    .unwrap();
    assert_eq!(
        s.urls,
        vec!["http://10.0.0.5:47615", "http://192.168.1.10:47615"]
    );
    assert_eq!(s.instance, "POS Studio 3f2a9c1b");
    assert_eq!(s.store_id.as_deref(), Some("s1"));
    assert_eq!(s.store_name.as_deref(), Some("Tạp hoá"));
    assert_eq!(s.api_version, "1");
    assert_eq!(s.app_version, "0.1.0");

    // IPv6 toàn cục đứng sau IPv4, có ngoặc vuông.
    let v6: Vec<IpAddr> = vec!["2001:db8::1".parse().unwrap(), "10.0.0.5".parse().unwrap()];
    let s = parse_resolved("x._posstudio._tcp.local.", &records, &v6, 1).unwrap();
    assert_eq!(s.urls, vec!["http://10.0.0.5:1", "http://[2001:db8::1]:1"]);

    // Chỉ có link-local, hoặc không phải máy chủ POS Studio (thiếu `api`): bỏ.
    let ll: Vec<IpAddr> = vec!["fe80::1".parse().unwrap(), "169.254.1.2".parse().unwrap()];
    assert!(parse_resolved("x._posstudio._tcp.local.", &records, &ll, 1).is_none());
    assert!(
        parse_resolved(
            "x._posstudio._tcp.local.",
            &txt(&[("store_id", "s1")]),
            &v6,
            1
        )
        .is_none()
    );

    // Chưa thiết lập.
    let s = parse_resolved(
        "POS Studio (chua thiet lap)._posstudio._tcp.local.",
        &txt(&[("api", "1"), ("app", "0.1.0")]),
        &v6,
        1,
    )
    .unwrap();
    assert_eq!(s.store_id, None);
    assert_eq!(s.store_name, None);
}

#[test]
fn is_lan_ipv4_ranges() {
    for ip in [
        "192.168.1.1",
        "10.1.2.3",
        "172.20.0.1",
        "172.16.0.1",
        "172.31.255.255",
    ] {
        assert!(is_lan_ipv4(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "172.32.0.1",
        "172.15.0.1",
        "8.8.8.8",
        "127.0.0.1",
        "169.254.1.1",
    ] {
        assert!(!is_lan_ipv4(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn lan_addresses_are_private_ipv4_with_port() {
    for a in lan_addresses(47615) {
        let sa: SocketAddrV4 = a
            .parse()
            .unwrap_or_else(|_| panic!("không phải ip:port: {a}"));
        assert_eq!(sa.port(), 47615);
        assert!(is_lan_ipv4(*sa.ip()), "{a}");
    }
}

#[tokio::test]
async fn pairing_code_lists_lan_addresses() {
    let dir = tempfile::tempdir().unwrap();
    let (db, ids) = pos_core::testing::seeded_db_at(&dir.path().join("pos.db"));
    drop(db);
    let server = serve(ServerConfig {
        data_dir: dir.path().to_path_buf(),
        bind: (Ipv4Addr::LOCALHOST, 0).into(),
        advertise: false,
        dev_cors_origins: Vec::new(),
        safety: pos_api::SafetyConfig::for_test(),
    })
    .await
    .unwrap();
    let port = server.local_addr.port();
    let router = server.router_for_test();
    let v = ("x-pos-api-version", "1".to_string());
    let dev = ("x-device-token", ids.device_token.clone());
    let (status, login) = send(
        &router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": "chu", "password": SEED_PASSWORD})),
        &[v.clone(), dev.clone()],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{login}");
    let auth = (
        "authorization",
        format!("Bearer {}", login["session_token"].as_str().unwrap()),
    );
    let (status, body) = send(
        &router,
        Method::POST,
        "/api/v1/devices/pairing-codes",
        Some(json!({})),
        &[v, dev, auth],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let addresses = body["addresses"].as_array().unwrap();
    // Máy không có mạng LAN thì danh sách rỗng; có thì mỗi phần tử là ip:cổng LAN của server.
    for a in addresses {
        let sa: SocketAddrV4 = a.as_str().unwrap().parse().unwrap();
        assert_eq!(sa.port(), port);
        assert!(is_lan_ipv4(*sa.ip()), "{a}");
    }
    assert_eq!(addresses.len(), lan_addresses(port).len(), "{addresses:?}");
    server.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[cfg(feature = "discovery")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "cần multicast trên máy thật (tường lửa Windows phải cho UDP 5353)"]
async fn advertise_then_browse_finds_store() {
    let dir = tempfile::tempdir().unwrap();
    let (db, ids) = pos_core::testing::seeded_db_at(&dir.path().join("pos.db"));
    drop(db);
    let server = serve(ServerConfig {
        data_dir: dir.path().to_path_buf(),
        bind: (Ipv4Addr::UNSPECIFIED, 0).into(),
        advertise: true,
        dev_cors_origins: Vec::new(),
        safety: pos_api::SafetyConfig::for_test(),
    })
    .await
    .unwrap();
    let port = server.local_addr.port();
    let found = pos_api::discovery::browse(Duration::from_secs(3))
        .await
        .unwrap();
    let mine = found
        .iter()
        .find(|s| s.store_id.as_deref() == Some(ids.store_id.as_str()))
        .unwrap_or_else(|| panic!("không thấy cửa hàng: {found:?}"));
    assert_eq!(mine.store_name.as_deref(), Some("Tạp hoá Test"));
    assert_eq!(mine.api_version, "1");
    assert_eq!(mine.epoch, Some(1), "TXT có kỷ nguyên máy chính");
    assert!(
        mine.urls.iter().all(|u| u.ends_with(&format!(":{port}"))),
        "{:?}",
        mine.urls
    );

    server.shutdown_and_wait(Duration::from_secs(5)).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let after = pos_api::discovery::browse(Duration::from_secs(3))
        .await
        .unwrap();
    assert!(
        after
            .iter()
            .all(|s| s.store_id.as_deref() != Some(ids.store_id.as_str())),
        "vẫn thấy sau khi tắt: {after:?}"
    );
}

#[tokio::test]
async fn store_settings_change_triggers_readvertise() {
    use pos_api::hub::EventHub;
    use pos_core::events::{DomainEvent, EventKind};

    let event = |kind, ids: &[&str]| DomainEvent {
        kind,
        ids: ids.iter().map(|s| s.to_string()).collect(),
        truncated: false,
        seq: 1,
        origin_device_id: "d".into(),
    };
    let hub = EventHub::new();
    // Cài đặt khác (vd. `sales`) không quảng bá lại.
    hub.publish(vec![event(EventKind::SettingsChanged, &["sales"])], false);
    let waited = tokio::time::timeout(Duration::from_millis(100), hub.store_changed()).await;
    assert!(
        waited.is_err(),
        "đổi cài đặt bán hàng không cần quảng bá lại"
    );
    // Đổi tên cửa hàng / vừa thiết lập thì có.
    hub.publish(vec![event(EventKind::SettingsChanged, &["store"])], false);
    tokio::time::timeout(Duration::from_secs(1), hub.store_changed())
        .await
        .expect("đổi thông tin cửa hàng phải quảng bá lại");
    // Hub tắt cũng đánh thức (tác vụ mDNS gỡ quảng bá).
    hub.shutdown();
    tokio::time::timeout(Duration::from_secs(1), hub.store_changed())
        .await
        .expect("hub tắt phải đánh thức tác vụ mDNS");
}
