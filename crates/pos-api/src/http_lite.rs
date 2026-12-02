//! Client HTTP/1.1 tối giản (chỉ `http://`, `Content-Length`, `Connection: close`, có thời hạn)
//! cho các lần hỏi máy khác trong LAN: `proof::verify_server`, `pos-server --pair`, chặn hai máy
//! chính và kiểm máy chính còn sống khi nâng (Task 8). Không theo chuyển hướng, không đọc
//! `Transfer-Encoding: chunked` (server của mình luôn trả độ dài cố định).

use std::io;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::API_VERSION;

/// Phản hồi lớn hơn từng này thì bỏ (các câu trả lời JSON ở đây chỉ vài KB).
pub const MAX_RESPONSE: usize = 256 * 1024;

/// Một phản hồi đã đọc.
#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    pub status: u16,
    /// Thân JSON; `Value::Null` khi rỗng / không phải JSON.
    pub body: Value,
}

/// `http://host[:port][/path]` → `(authority, path)`; `None` khi không phải `http://` hợp lệ.
pub fn split_url(url: &str) -> Option<(String, String)> {
    let rest = url.trim().strip_prefix("http://")?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains(['?', '#', '@', ' ', '\\']) {
        return None;
    }
    if path.contains([' ', '\r', '\n']) {
        return None;
    }
    Some((authority.to_string(), path.to_string()))
}

/// Ghép `base` (`http://host:port`, có thể có `/` cuối) với `path` (bắt đầu bằng `/`).
pub fn join(base: &str, path: &str) -> String {
    format!("{}{path}", base.trim().trim_end_matches('/'))
}

fn bad_url() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "địa chỉ phải dạng http://host:cổng",
    )
}

/// Địa chỉ để nối TCP: thêm cổng 80 khi thiếu.
fn connect_target(authority: &str) -> String {
    let has_port = if let Some(v6) = authority.strip_prefix('[') {
        v6.split_once(']')
            .is_some_and(|(_, after)| after.starts_with(':'))
    } else {
        authority.contains(':')
    };
    if has_port {
        authority.to_string()
    } else {
        format!("{authority}:80")
    }
}

/// Gửi một request (thân JSON tuỳ chọn) với header phiên bản API và `extra_headers`.
pub async fn request(
    method: &str,
    url: &str,
    body: Option<&Value>,
    extra_headers: &[(&str, &str)],
    timeout: Duration,
) -> io::Result<Response> {
    let (authority, path) = split_url(url).ok_or_else(bad_url)?;
    let body = body.map(Value::to_string).unwrap_or_default();
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {authority}\r\nX-Pos-Api-Version: {API_VERSION}\r\n\
         Accept: application/json\r\nConnection: close\r\n"
    );
    for (k, v) in extra_headers {
        if k.contains(['\r', '\n', ':']) || v.contains(['\r', '\n']) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "header hỏng"));
        }
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if method != "GET" || !body.is_empty() {
        head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    head.push_str("\r\n");
    head.push_str(&body);
    let target = connect_target(&authority);
    let exchange = async {
        let mut stream = TcpStream::connect(target).await?;
        stream.write_all(head.as_bytes()).await?;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > MAX_RESPONSE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "phản hồi quá lớn",
                ));
            }
        }
        Ok::<_, io::Error>(buf)
    };
    let raw = tokio::time::timeout(timeout, exchange)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "quá thời hạn"))??;
    parse_response(&raw)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "phản hồi HTTP hỏng"))
}

/// `GET url` → phản hồi JSON.
pub async fn get_json(url: &str, timeout: Duration) -> io::Result<Response> {
    request("GET", url, None, &[], timeout).await
}

/// `POST url` với thân JSON → phản hồi JSON.
pub async fn post_json(url: &str, body: &Value, timeout: Duration) -> io::Result<Response> {
    request("POST", url, Some(body), &[], timeout).await
}

/// Đọc phản hồi HTTP/1.x: dòng trạng thái, bỏ `Transfer-Encoding` (không hỗ trợ), thân JSON.
pub fn parse_response(raw: &[u8]) -> Option<Response> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    let status_line = head.lines().next()?;
    let mut parts = status_line.split_whitespace();
    if !parts.next()?.starts_with("HTTP/1.") {
        return None;
    }
    let status: u16 = parts.next()?.parse().ok()?;
    if head
        .lines()
        .any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:"))
    {
        return None;
    }
    let body = &raw[split + 4..];
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(body).unwrap_or(Value::Null)
    };
    Some(Response { status, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_url_accepts_only_http() {
        assert_eq!(
            split_url("http://192.168.1.10:47615"),
            Some(("192.168.1.10:47615".into(), "/".into()))
        );
        assert_eq!(
            split_url("http://[::1]:47615/api/v1/health"),
            Some(("[::1]:47615".into(), "/api/v1/health".into()))
        );
        assert_eq!(split_url("https://x:1"), None);
        assert_eq!(split_url("http://"), None);
        assert_eq!(split_url("http://a@b:1/"), None);
        assert_eq!(join("http://a:1/", "/x"), "http://a:1/x");
        assert_eq!(connect_target("a"), "a:80");
        assert_eq!(connect_target("a:5"), "a:5");
        assert_eq!(connect_target("[::1]"), "[::1]:80");
        assert_eq!(connect_target("[::1]:7"), "[::1]:7");
    }

    #[test]
    fn parse_response_reads_status_and_json() {
        let ok = b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 13\r\n\r\n{\"proof\":\"ab\"}";
        let r = parse_response(ok).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body["proof"], "ab");
        let err = parse_response(b"HTTP/1.1 404 Not Found\r\n\r\n{\"proof\":\"ab\"}").unwrap();
        assert_eq!(err.status, 404);
        assert_eq!(parse_response(b"rac"), None);
        let chunked = b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n";
        assert_eq!(parse_response(chunked), None);
    }
}
