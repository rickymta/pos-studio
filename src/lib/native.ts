import { invoke, isTauri } from '@tauri-apps/api/core';
import type { components } from '@/lib/api/schema';

export type DeviceMode = 'main' | 'counter' | 'mobile';

export interface ConnectionInfo {
  mode: DeviceMode | null;
  base_url: string | null;
  app_version: string;
  /** `PORT_IN_USE` hoặc `SERVER_START_FAILED` khi máy chủ nhúng không chạy được. */
  error?: string | null;
}

function browserFallback(): ConnectionInfo {
  return {
    mode: 'main',
    base_url: import.meta.env.VITE_API_URL ?? 'http://127.0.0.1:47615',
    app_version: 'dev',
  };
}

export function getConnection(): Promise<ConnectionInfo> {
  if (!isTauri()) return Promise.resolve(browserFallback());
  return invoke<ConnectionInfo>('get_connection');
}

/** Từ chối với `"INVALID_SERVER_URL"` nếu địa chỉ máy chính không hợp lệ. */
export function setMode(mode: DeviceMode, serverUrl?: string): Promise<ConnectionInfo> {
  if (!isTauri()) return Promise.resolve(browserFallback());
  return invoke<ConnectionInfo>('set_mode', { mode, serverUrl });
}

// ===== In hoá đơn nhiệt (chỉ có trong ứng dụng desktop) =====

export type ReceiptData = components['schemas']['ReceiptDto'];
export type PrinterConfig = components['schemas']['PrinterConfigDto'];
export type Paper = components['schemas']['PaperDto'];

/** Lý do từ chối khi gọi lệnh in ngoài ứng dụng desktop (trình duyệt). */
export const PRINT_UNAVAILABLE = 'PRINT_UNAVAILABLE';

/** Mã lỗi các lệnh in từ chối. */
export type PrintErrorCode =
  'PRINTER_UNREACHABLE' | 'PRINTER_NOT_FOUND' | 'PRINT_FAILED' | typeof PRINT_UNAVAILABLE;

/** In được không: chỉ ứng dụng desktop gửi được lệnh tới máy in. */
export function canPrint(): boolean {
  return isTauri();
}

function printCommand<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  // Từ chối bằng chuỗi mã lỗi, giống lỗi của lệnh Tauri.
  if (!isTauri()) return Promise.reject(PRINT_UNAVAILABLE);
  return invoke<T>(cmd, args);
}

/** In `config.copies` bản hoá đơn; `openDrawer` mở ngăn kéo ở bản đầu. */
export function printReceipt(
  receipt: ReceiptData,
  config: PrinterConfig,
  openDrawer: boolean,
): Promise<void> {
  return printCommand<void>('print_receipt', { receipt, config, openDrawer });
}

export function printTest(config: PrinterConfig): Promise<void> {
  return printCommand<void>('print_test', { config });
}

export function openCashDrawer(config: PrinterConfig): Promise<void> {
  return printCommand<void>('open_cash_drawer', { config });
}

/** Tên các máy in của hệ điều hành. */
export function listPrinters(): Promise<string[]> {
  return printCommand<string[]>('list_printers');
}

/** Ảnh xem trước hoá đơn, PNG base64 (hiện bằng `data:image/png;base64,…`). */
export function receiptPreview(receipt: ReceiptData, paper: Paper): Promise<string> {
  return printCommand<string>('receipt_preview', { receipt, paper });
}
