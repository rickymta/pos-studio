//! Gửi byte ESC/POS tới máy in: TCP 9100 (máy in mạng) hoặc máy in của hệ điều hành.

use std::fmt;
use std::io::Write;
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Cổng in thô mặc định của máy in mạng (JetDirect / AppSocket).
pub const DEFAULT_PORT: u16 = 9100;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Nơi gửi lệnh in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// `host:port` hoặc `host` (cổng 9100).
    Network(String),
    /// Tên máy in của hệ điều hành.
    System(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintError {
    /// Không kết nối được máy in mạng (sai địa chỉ, máy tắt, hết thời gian chờ).
    Unreachable(String),
    /// Không có máy in tên này (hoặc chưa cấu hình máy in).
    NotFound(String),
    /// Kết nối được nhưng gửi lệnh in thất bại.
    Failed(String),
}

impl PrintError {
    /// Mã lỗi trả cho giao diện.
    pub fn code(&self) -> &'static str {
        match self {
            PrintError::Unreachable(_) => "PRINTER_UNREACHABLE",
            PrintError::NotFound(_) => "PRINTER_NOT_FOUND",
            PrintError::Failed(_) => "PRINT_FAILED",
        }
    }
}

impl fmt::Display for PrintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            PrintError::Unreachable(m) | PrintError::NotFound(m) | PrintError::Failed(m) => m,
        };
        write!(f, "{}: {msg}", self.code())
    }
}

impl std::error::Error for PrintError {}

/// Gửi toàn bộ `bytes` tới máy in.
///
/// - `Network`: `TcpStream::connect_timeout` 3 s cho từng địa chỉ phân giải được, ghi với
///   timeout 5 s;
/// - `System`: Windows qua spooler (job datatype `RAW`), macOS / Linux qua `lp -o raw`.
pub fn send(t: &Target, bytes: &[u8]) -> Result<(), PrintError> {
    match t {
        Target::Network(addr) => send_tcp(addr, bytes),
        Target::System(name) => {
            if name.trim().is_empty() {
                return Err(PrintError::NotFound("chưa chọn máy in".into()));
            }
            send_system(name.trim(), bytes)
        }
    }
}

fn resolve(addr: &str) -> Result<Vec<SocketAddr>, PrintError> {
    let addr = addr.trim();
    if addr.is_empty() {
        return Err(PrintError::Unreachable("chưa nhập địa chỉ máy in".into()));
    }
    if let Ok(a) = addr.parse::<SocketAddr>() {
        return Ok(vec![a]);
    }
    if let Ok(ip) = addr.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, DEFAULT_PORT)]);
    }
    let with_port = if addr.contains(':') {
        addr.to_string()
    } else {
        format!("{addr}:{DEFAULT_PORT}")
    };
    let addrs: Vec<SocketAddr> = with_port
        .to_socket_addrs()
        .map_err(|e| PrintError::Unreachable(format!("{addr}: {e}")))?
        .collect();
    if addrs.is_empty() {
        return Err(PrintError::Unreachable(format!(
            "{addr}: không phân giải được"
        )));
    }
    Ok(addrs)
}

fn send_tcp(addr: &str, bytes: &[u8]) -> Result<(), PrintError> {
    let mut last = None;
    for a in resolve(addr)? {
        match TcpStream::connect_timeout(&a, CONNECT_TIMEOUT) {
            Ok(mut stream) => {
                let failed = |e: std::io::Error| PrintError::Failed(format!("{a}: {e}"));
                stream
                    .set_write_timeout(Some(WRITE_TIMEOUT))
                    .map_err(failed)?;
                stream.write_all(bytes).map_err(failed)?;
                stream.flush().map_err(failed)?;
                // Báo hết dữ liệu để máy in (hoặc bộ chia sẻ) bắt đầu in ngay.
                let _ = stream.shutdown(std::net::Shutdown::Write);
                return Ok(());
            }
            Err(e) => last = Some(format!("{a}: {e}")),
        }
    }
    Err(PrintError::Unreachable(
        last.unwrap_or_else(|| addr.to_string()),
    ))
}

#[cfg(windows)]
fn send_system(name: &str, bytes: &[u8]) -> Result<(), PrintError> {
    use printers::common::base::job::PrinterJobOptions;
    use printers::common::converters::Converter;

    let printer = printers::get_printer_by_name(name)
        .ok_or_else(|| PrintError::NotFound(format!("không có máy in \"{name}\"")))?;
    // `printers` gửi qua winspool: StartDocPrinterW với datatype RAW rồi WritePrinter, nên byte
    // ESC/POS không bị driver chuyển đổi.
    printer
        .print(
            bytes,
            PrinterJobOptions {
                name: Some("POS Studio"),
                raw_properties: &[("document-format", "RAW")],
                converter: Converter::None,
            },
        )
        .map(|_| ())
        .map_err(|e| PrintError::Failed(e.message))
}

#[cfg(not(windows))]
fn send_system(name: &str, bytes: &[u8]) -> Result<(), PrintError> {
    use std::process::{Command, Stdio};

    let mut child = Command::new("lp")
        .args(["-d", name, "-o", "raw", "-t", "POS Studio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| PrintError::Failed(format!("không chạy được lp: {e}")))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(bytes)
            .map_err(|e| PrintError::Failed(e.to_string()))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| PrintError::Failed(e.to_string()))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let lower = err.to_lowercase();
    if lower.contains("does not exist") || lower.contains("unknown destination") {
        Err(PrintError::NotFound(err))
    } else {
        Err(PrintError::Failed(err))
    }
}

/// Tên các máy in của hệ điều hành (Windows: spooler; macOS / Linux: `lpstat -e`), sắp xếp.
pub fn list_system_printers() -> Vec<String> {
    let mut names = system_printer_names();
    names.sort();
    names.dedup();
    names
}

#[cfg(windows)]
fn system_printer_names() -> Vec<String> {
    printers::get_printers()
        .into_iter()
        .map(|p| p.system_name)
        .collect()
}

#[cfg(not(windows))]
fn system_printer_names() -> Vec<String> {
    std::process::Command::new("lpstat")
        .arg("-e")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}
