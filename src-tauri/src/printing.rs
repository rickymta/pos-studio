//! Lệnh in hoá đơn nhiệt: chỉ chuyển tham số sang `pos-print` và chạy trên luồng chặn (dựng ảnh,
//! mạng, spooler đều chặn). Lỗi trả về là mã `PRINTER_UNREACHABLE`, `PRINTER_NOT_FOUND` hoặc
//! `PRINT_FAILED`.

use pos_print::{Paper, PrintError, PrinterSetup, ReceiptData, ShiftCloseData};

/// Cấu hình máy in giao diện đọc từ `GET /settings/printer` rồi truyền nguyên vào lệnh.
pub type PrinterConfigArg = PrinterSetup;

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, PrintError> + Send + 'static,
) -> Result<T, String> {
    match tauri::async_runtime::spawn_blocking(f).await {
        Ok(r) => r.map_err(|e| e.code().to_string()),
        Err(_) => Err(PrintError::Failed(String::new()).code().to_string()),
    }
}

/// In `config.copies` bản hoá đơn; ngăn kéo (nếu `open_drawer`) chỉ mở ở bản đầu.
#[tauri::command]
pub async fn print_receipt(
    receipt: ReceiptData,
    config: PrinterConfigArg,
    open_drawer: bool,
) -> Result<(), String> {
    blocking(move || pos_print::print_receipt(&receipt, &config, open_drawer)).await
}

/// In trang thử.
#[tauri::command]
pub async fn print_test(config: PrinterConfigArg) -> Result<(), String> {
    blocking(move || pos_print::print_test(&config)).await
}

/// Mở ngăn kéo đựng tiền qua máy in.
#[tauri::command]
pub async fn open_cash_drawer(config: PrinterConfigArg) -> Result<(), String> {
    blocking(move || pos_print::open_cash_drawer(&config)).await
}

/// Tên các máy in của hệ điều hành.
#[tauri::command]
pub async fn list_printers() -> Vec<String> {
    blocking(|| Ok(pos_print::list_system_printers()))
        .await
        .unwrap_or_default()
}

/// Ảnh xem trước hoá đơn, PNG base64.
#[tauri::command]
pub async fn receipt_preview(receipt: ReceiptData, paper: Paper) -> Result<String, String> {
    blocking(move || pos_print::receipt_preview(&receipt, paper)).await
}

/// In một bản phiếu chốt ca; `summary` là JSON của `GET /shifts/{id}/summary`.
#[tauri::command]
pub async fn print_shift_close(
    summary: ShiftCloseData,
    config: PrinterConfigArg,
) -> Result<(), String> {
    blocking(move || pos_print::print_shift_close(&summary, &config)).await
}

/// Ảnh xem trước phiếu chốt ca, PNG base64.
#[tauri::command]
pub async fn shift_close_preview(summary: ShiftCloseData, paper: Paper) -> Result<String, String> {
    blocking(move || pos_print::shift_close_preview(&summary, paper)).await
}

/// Mở hộp thoại in của hệ điều hành cho trang đang hiện (tem mã vạch, phiếu A4; T17):
/// `Webview::print()` — WebView2 chạy `window.print()`, macOS mở hộp in của WKWebView (vốn bỏ
/// qua `window.print()`), Linux hộp in GTK. Lệnh đồng bộ nên chạy trên luồng chính như webview
/// đòi hỏi; trên Windows lệnh trả về ngay, hộp thoại hiện sau đó.
#[tauri::command]
pub fn print_page(webview: tauri::Webview) -> Result<(), String> {
    webview
        .print()
        .map_err(|_| PrintError::Failed(String::new()).code().to_string())
}
