//! Mã QR ghép nối hiện trên hộp "Thêm thiết bị" của máy chính (A9): điện thoại quét thay vì gõ
//! địa chỉ và mã. QR chỉ chứa những gì màn hình đã hiện (cửa hàng, mã 6 số, địa chỉ LAN); mã vẫn
//! hết hạn sau 5 phút và bị huỷ sau 5 lần sai. Không đặt QR / mã vào log hay URL của request.

/// Phiên bản định dạng QR; điện thoại từ chối phiên bản lạ.
pub const QR_VERSION: &str = "1";
/// Số địa chỉ tối đa trong QR (QR ngắn thì dễ quét).
pub const MAX_ADDRESSES: usize = 4;

/// `ip:cổng` (hoặc `[ipv6]:cổng`) chỉ gồm ký tự an toàn trong query string.
fn safe_address(a: &str) -> bool {
    !a.is_empty()
        && a.len() <= 64
        && a.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '[' | ']'))
}

/// `posstudio://pair?v=1&s=<store_id>&c=<mã>&u=http://<ip:cổng>&u=…`: giữ thứ tự `addresses`,
/// tối đa [`MAX_ADDRESSES`] địa chỉ, bỏ địa chỉ có ký tự lạ.
pub fn payload(store_id: &str, code: &str, addresses: &[String]) -> String {
    let mut out = format!("posstudio://pair?v={QR_VERSION}&s={store_id}&c={code}");
    for a in addresses
        .iter()
        .filter(|a| safe_address(a))
        .take(MAX_ADDRESSES)
    {
        out.push_str("&u=http://");
        out.push_str(a);
    }
    out
}

/// Ảnh SVG của QR (dùng lại bộ dựng QR của VietQR).
pub fn svg(payload: &str) -> String {
    pos_core::sales::vietqr::qr_svg(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_keeps_order_and_caps_addresses() {
        let addrs: Vec<String> = [
            "192.168.1.10:47615",
            "10.0.0.2:47615",
            "bad&x=1",
            "172.16.0.3:47615",
            "192.168.2.4:47615",
            "192.168.3.5:47615",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            payload("s-1", "123456", &addrs),
            "posstudio://pair?v=1&s=s-1&c=123456&u=http://192.168.1.10:47615\
             &u=http://10.0.0.2:47615&u=http://172.16.0.3:47615&u=http://192.168.2.4:47615"
        );
        assert_eq!(
            payload("s-1", "000001", &[]),
            "posstudio://pair?v=1&s=s-1&c=000001"
        );
        assert!(svg("posstudio://pair?v=1").starts_with("<svg"));
    }
}
