//! Tìm máy chính trong LAN (N11): quảng bá / tìm dịch vụ mDNS `_posstudio._tcp.local.` bằng
//! crate `mdns-sd`, và liệt kê địa chỉ IPv4 LAN của máy chính (hiện trên hộp "Thêm thiết bị").
//!
//! Các hàm dựng / đọc TXT là hàm thuần (luôn có). Phần chạm mạng (`Advertiser`, `browse`,
//! `lan_addresses`) cần feature `discovery` (mặc định bật). Lỗi mDNS không bao giờ làm hỏng
//! server: mDNS bị chặn thì quầy vẫn nhập IP tay được (spec 13).

use std::net::{IpAddr, Ipv4Addr};

/// Loại dịch vụ mDNS của máy chính POS Studio.
pub const SERVICE_TYPE: &str = "_posstudio._tcp.local.";
/// Giới hạn byte của tên cửa hàng trong TXT.
pub const STORE_NAME_MAX_BYTES: usize = 60;
/// Các khoá `settings` mà khi đổi thì phải quảng bá lại (TXT mới).
pub const STORE_SETTING_KEYS: &[&str] = &["store_id", "store"];

/// Nội dung quảng bá của một máy chính.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advert {
    /// `None` khi chưa thiết lập cửa hàng.
    pub store_id: Option<String>,
    pub store_name: Option<String>,
    /// Kỷ nguyên máy chính (V12); `None` khi chưa thiết lập.
    pub epoch: Option<i64>,
    pub api_version: String,
    pub app_version: String,
    pub port: u16,
}

/// Một máy chính tìm thấy qua mDNS (vỏ Tauri trả nguyên cho giao diện).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct DiscoveredServer {
    pub instance: String,
    pub store_id: Option<String>,
    pub store_name: Option<String>,
    pub api_version: String,
    pub app_version: String,
    /// Kỷ nguyên máy chính trong TXT (`None` với bản cũ / chưa thiết lập).
    pub epoch: Option<i64>,
    /// `http://ip:port`, IPv4 trước.
    pub urls: Vec<String>,
}

/// Cắt `s` còn tối đa `max` byte mà không vỡ ký tự UTF-8.
fn truncate_utf8(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// TXT của quảng bá: `store_id`, `store` (≤ 60 byte), `epoch`, `api`, `app`. Chưa thiết lập thì
/// không có `store_id` / `store` / `epoch`.
pub fn txt_records(a: &Advert) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(id) = a.store_id.as_deref().filter(|s| !s.is_empty()) {
        out.push(("store_id".to_string(), id.to_string()));
        if let Some(name) = a.store_name.as_deref() {
            out.push((
                "store".to_string(),
                truncate_utf8(name.trim(), STORE_NAME_MAX_BYTES).to_string(),
            ));
        }
        if let Some(epoch) = a.epoch {
            out.push(("epoch".to_string(), epoch.to_string()));
        }
    }
    out.push(("api".to_string(), a.api_version.clone()));
    out.push(("app".to_string(), a.app_version.clone()));
    out
}

/// Tên instance (chỉ ASCII): `POS Studio <8 ký tự cuối store_id>`, chưa thiết lập thì
/// `POS Studio (chua thiet lap)`.
pub fn instance_name(a: &Advert) -> String {
    match a.store_id.as_deref().filter(|s| !s.is_empty()) {
        Some(id) => {
            let ascii: String = id.chars().filter(char::is_ascii_alphanumeric).collect();
            let tail = &ascii[ascii.len().saturating_sub(8)..];
            format!("POS Studio {tail}")
        }
        None => "POS Studio (chua thiet lap)".to_string(),
    }
}

/// Tên instance đọc được từ fullname (`<instance>.<SERVICE_TYPE>`), bỏ thoát `\.` / `\\`.
fn instance_from_fullname(fullname: &str) -> String {
    let raw = fullname
        .strip_suffix(SERVICE_TYPE)
        .map(|s| s.strip_suffix('.').unwrap_or(s))
        .unwrap_or(fullname);
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn is_link_local(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

fn url_for(ip: &IpAddr, port: u16) -> String {
    match ip {
        IpAddr::V4(v4) => format!("http://{v4}:{port}"),
        IpAddr::V6(v6) => format!("http://[{v6}]:{port}"),
    }
}

/// Dựng `DiscoveredServer` từ một bản ghi đã phân giải. Bỏ địa chỉ link-local (`169.254.x`,
/// `fe80::/10`); IPv4 trước (tăng dần), rồi IPv6. `None` khi không phải máy chủ POS Studio
/// (thiếu `api`) hoặc không còn địa chỉ dùng được.
pub fn parse_resolved(
    fullname: &str,
    txt: &[(String, String)],
    addrs: &[IpAddr],
    port: u16,
) -> Option<DiscoveredServer> {
    let get = |k: &str| {
        txt.iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.clone())
    };
    let api_version = get("api")?;
    let mut ips: Vec<IpAddr> = addrs
        .iter()
        .copied()
        .filter(|ip| !is_link_local(ip))
        .collect();
    ips.sort_by_key(|ip| (ip.is_ipv6(), *ip));
    ips.dedup();
    if ips.is_empty() {
        return None;
    }
    Some(DiscoveredServer {
        instance: instance_from_fullname(fullname),
        store_id: get("store_id").filter(|s| !s.is_empty()),
        store_name: get("store").filter(|s| !s.is_empty()),
        api_version,
        app_version: get("app").unwrap_or_default(),
        epoch: get("epoch").and_then(|e| e.trim().parse::<i64>().ok()),
        urls: ips.iter().map(|ip| url_for(ip, port)).collect(),
    })
}

#[cfg_attr(not(feature = "discovery"), allow(dead_code))]
/// Gộp `s` vào danh sách: cùng `store_id` (hoặc cùng instance khi chưa thiết lập) thì hợp
/// `urls` (giữ thứ tự, bỏ trùng).
fn merge(out: &mut Vec<DiscoveredServer>, s: DiscoveredServer) {
    let same = out.iter_mut().find(|o| match (&o.store_id, &s.store_id) {
        (Some(a), Some(b)) => a == b,
        (None, None) => o.instance == s.instance,
        _ => false,
    });
    match same {
        Some(o) => {
            for u in s.urls {
                if !o.urls.contains(&u) {
                    o.urls.push(u);
                }
            }
            // IPv4 trước.
            o.urls.sort_by_key(|u| u.contains('['));
        }
        None => out.push(s),
    }
}

/// Sắp theo tên cửa hàng (chưa thiết lập ở cuối), rồi instance.
#[cfg_attr(not(feature = "discovery"), allow(dead_code))]
fn sort_servers(out: &mut [DiscoveredServer]) {
    out.sort_by(|a, b| {
        (a.store_name.is_none(), &a.store_name, &a.instance).cmp(&(
            b.store_name.is_none(),
            &b.store_name,
            &b.instance,
        ))
    });
}

/// IPv4 riêng (10/8, 172.16/12, 192.168/16).
pub fn is_lan_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_private()
}

/// Các địa chỉ `ip:port` IPv4 LAN của máy này (không loopback, không link-local), sắp tăng dần.
/// Không có feature `discovery` hoặc không đọc được giao diện mạng thì trả rỗng.
pub fn lan_addresses(port: u16) -> Vec<String> {
    #[cfg(feature = "discovery")]
    {
        let mut ips: Vec<Ipv4Addr> = match if_addrs::get_if_addrs() {
            Ok(ifs) => ifs
                .into_iter()
                .filter_map(|i| match i.ip() {
                    IpAddr::V4(v4) if !i.is_loopback() && is_lan_ipv4(v4) => Some(v4),
                    _ => None,
                })
                .collect(),
            Err(e) => {
                eprintln!("[pos-api] không đọc được địa chỉ mạng: {e}");
                Vec::new()
            }
        };
        ips.sort();
        ips.dedup();
        ips.into_iter().map(|ip| format!("{ip}:{port}")).collect()
    }
    #[cfg(not(feature = "discovery"))]
    {
        let _ = port;
        Vec::new()
    }
}

#[cfg(feature = "discovery")]
pub use mdns::{Advertiser, browse};

#[cfg(feature = "discovery")]
mod mdns {
    use std::net::IpAddr;
    use std::time::{Duration, Instant};

    use mdns_sd::{RecvTimeoutError, ServiceDaemon, ServiceEvent, ServiceInfo};

    use super::{
        Advert, DiscoveredServer, SERVICE_TYPE, instance_name, merge, parse_resolved, sort_servers,
        txt_records,
    };
    use crate::BoxError;

    /// Chờ daemon xác nhận gỡ quảng bá / tắt tối đa từng này.
    const STOP_WAIT: Duration = Duration::from_secs(1);

    fn service_info(a: &Advert) -> Result<ServiceInfo, BoxError> {
        // Tên máy (bản ghi A/AAAA) riêng cho từng cửa hàng; chưa thiết lập thì ngẫu nhiên.
        let suffix: String = match a.store_id.as_deref().filter(|s| !s.is_empty()) {
            Some(id) => id.chars().filter(char::is_ascii_alphanumeric).collect(),
            None => pos_core::ids::new_id().replace('-', ""),
        };
        let tail = &suffix[suffix.len().saturating_sub(8)..];
        let host = format!("posstudio-{}-{}.local.", tail.to_ascii_lowercase(), a.port);
        let txt = txt_records(a);
        let info = ServiceInfo::new(SERVICE_TYPE, &instance_name(a), &host, (), a.port, &txt[..])?
            .enable_addr_auto();
        Ok(info)
    }

    /// Quảng bá mDNS của máy chính (giữ daemon chạy tới khi `stop`).
    pub struct Advertiser {
        daemon: ServiceDaemon,
        fullname: String,
        current: Advert,
    }

    impl Advertiser {
        pub fn start(a: &Advert) -> Result<Advertiser, BoxError> {
            let daemon = ServiceDaemon::new()?;
            let info = service_info(a)?;
            let fullname = info.get_fullname().to_string();
            daemon.register(info)?;
            Ok(Advertiser {
                daemon,
                fullname,
                current: a.clone(),
            })
        }

        /// Quảng bá lại khi nội dung đổi (vd. vừa thiết lập, đổi tên cửa hàng). Lỗi chỉ ghi log.
        pub fn update(&mut self, a: &Advert) {
            if *a == self.current {
                return;
            }
            let info = match service_info(a) {
                Ok(i) => i,
                Err(e) => {
                    eprintln!("[pos-api] không dựng được quảng bá mDNS: {e}");
                    return;
                }
            };
            let fullname = info.get_fullname().to_string();
            if fullname != self.fullname
                && let Ok(rx) = self.daemon.unregister(&self.fullname)
            {
                let _ = rx.recv_timeout(STOP_WAIT);
            }
            match self.daemon.register(info) {
                Ok(()) => {
                    self.fullname = fullname;
                    self.current = a.clone();
                }
                Err(e) => eprintln!("[pos-api] không quảng bá lại mDNS: {e}"),
            }
        }

        /// Gỡ quảng bá (gửi "goodbye") rồi tắt daemon. Chặn tối đa ~2 giây.
        pub fn stop(self) {
            if let Ok(rx) = self.daemon.unregister(&self.fullname) {
                let _ = rx.recv_timeout(STOP_WAIT);
            }
            if let Ok(rx) = self.daemon.shutdown() {
                let _ = rx.recv_timeout(STOP_WAIT);
            }
        }
    }

    /// Tìm máy chính trong `timeout` (mặc định nên dùng 3 giây): gom `ServiceResolved`, gộp
    /// theo `store_id`, sắp theo tên cửa hàng.
    pub async fn browse(timeout: Duration) -> Result<Vec<DiscoveredServer>, BoxError> {
        let daemon = ServiceDaemon::new()?;
        let rx = daemon.browse(SERVICE_TYPE)?;
        let found = tokio::task::spawn_blocking(move || {
            let deadline = Instant::now() + timeout;
            let mut out: Vec<DiscoveredServer> = Vec::new();
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                match rx.recv_timeout(left) {
                    Ok(ServiceEvent::ServiceResolved(info)) => {
                        let txt: Vec<(String, String)> = info
                            .get_properties()
                            .iter()
                            .map(|p| (p.key().to_string(), p.val_str().to_string()))
                            .collect();
                        let addrs: Vec<IpAddr> = info
                            .get_addresses()
                            .iter()
                            .map(|a| a.to_ip_addr())
                            .collect();
                        if let Some(s) =
                            parse_resolved(info.get_fullname(), &txt, &addrs, info.get_port())
                        {
                            merge(&mut out, s);
                        }
                    }
                    Ok(_) => {}
                    Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            let _ = daemon.stop_browse(SERVICE_TYPE);
            if let Ok(rx) = daemon.shutdown() {
                let _ = rx.recv_timeout(STOP_WAIT);
            }
            sort_servers(&mut out);
            out
        })
        .await?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(store_id: Option<&str>, name: Option<&str>, urls: &[&str]) -> DiscoveredServer {
        DiscoveredServer {
            instance: format!("POS Studio {}", store_id.unwrap_or("x")),
            store_id: store_id.map(str::to_string),
            store_name: name.map(str::to_string),
            api_version: "1".into(),
            app_version: "0.1.0".into(),
            epoch: Some(1),
            urls: urls.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn merge_groups_by_store_and_sort_by_name() {
        let mut out = Vec::new();
        merge(
            &mut out,
            server(Some("b"), Some("Bách hoá"), &["http://[2001:db8::1]:1"]),
        );
        merge(
            &mut out,
            server(Some("b"), Some("Bách hoá"), &["http://10.0.0.2:1"]),
        );
        merge(&mut out, server(None, None, &["http://10.0.0.9:1"]));
        merge(
            &mut out,
            server(Some("a"), Some("An Phát"), &["http://10.0.0.3:1"]),
        );
        sort_servers(&mut out);
        let ids: Vec<_> = out.iter().map(|s| s.store_id.clone()).collect();
        assert_eq!(ids, vec![Some("a".into()), Some("b".into()), None]);
        assert_eq!(
            out[1].urls,
            vec!["http://10.0.0.2:1", "http://[2001:db8::1]:1"]
        );
    }

    #[test]
    fn instance_from_fullname_unescapes() {
        assert_eq!(
            instance_from_fullname("POS Studio 3f2a9c1b._posstudio._tcp.local."),
            "POS Studio 3f2a9c1b"
        );
        assert_eq!(
            instance_from_fullname("A\\.B._posstudio._tcp.local."),
            "A.B"
        );
    }
}
