import { invoke, isTauri } from '@tauri-apps/api/core';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';

export type DeviceMode = 'main' | 'counter' | 'mobile';

export interface ConnectionInfo {
  mode: DeviceMode | null;
  base_url: string | null;
  app_version: string;
  /** `PORT_IN_USE` hoặc `SERVER_START_FAILED` khi máy chủ nhúng không chạy được. */
  error?: string | null;
  /** Token thiết bị do vỏ giữ (`device.json`; trình duyệt: `pos.devCredentials`). */
  device_token?: string | null;
  device_id?: string | null;
  /** Cửa hàng của token (quầy phụ so với `/health` để biết đúng máy chính). */
  store_id?: string | null;
}

/** Một máy chính tìm thấy qua mDNS. */
export interface DiscoveredServer {
  instance: string;
  store_id: string | null;
  store_name: string | null;
  api_version: string;
  app_version: string;
  /** `http://ip:port`, IPv4 trước. */
  urls: string[];
}

// ===== Bản trình duyệt (chỉ để dev, N15) =====
// Mỗi profile trình duyệt là một thiết bị: chế độ ở `pos.devConnection`, token ở
// `pos.devCredentials`. Không có `pos.devConnection` thì là máy chính như trước, trừ khi URL
// có `?mode=counter` (hiện màn chọn chế độ).

const DEV_CONNECTION_KEY = 'pos.devConnection';
const DEV_CREDENTIALS_KEY = 'pos.devCredentials';
const INVALID_SERVER_URL = 'INVALID_SERVER_URL';

interface DevConnection {
  mode: DeviceMode;
  server_url: string | null;
}

interface DevCredentials {
  device_token: string;
  device_id: string;
  store_id: string;
}

function readJson<T>(key: string): T | null {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : null;
  } catch {
    return null;
  }
}

function devApiUrl(): string {
  return import.meta.env.VITE_API_URL ?? 'http://127.0.0.1:47615';
}

/** Luật gần giống `validate_server_url` của vỏ: `http(s)://host[:port]`, bỏ `/` cuối. */
function devServerUrl(raw: string | undefined): string | null {
  const url = (raw ?? '').trim().replace(/\/+$/, '');
  return /^https?:\/\/[^\s/?#@]+$/.test(url) ? url : null;
}

function browserConnection(): ConnectionInfo {
  const conn = readJson<DevConnection>(DEV_CONNECTION_KEY);
  const creds = readJson<DevCredentials>(DEV_CREDENTIALS_KEY);
  const askMode = new URLSearchParams(window.location.search).get('mode') === 'counter';
  const mode: DeviceMode | null = conn ? conn.mode : askMode ? null : 'main';
  return {
    mode,
    base_url: mode === 'main' ? devApiUrl() : mode ? (conn?.server_url ?? null) : null,
    app_version: 'dev',
    device_token: creds?.device_token ?? null,
    device_id: creds?.device_id ?? null,
    store_id: creds?.store_id ?? null,
  };
}

export function getConnection(): Promise<ConnectionInfo> {
  if (!isTauri()) return Promise.resolve(browserConnection());
  return invoke<ConnectionInfo>('get_connection');
}

/** Từ chối với `"INVALID_SERVER_URL"` nếu địa chỉ máy chính không hợp lệ. */
export function setMode(mode: DeviceMode, serverUrl?: string): Promise<ConnectionInfo> {
  if (!isTauri()) {
    let server_url: string | null = null;
    if (mode !== 'main') {
      server_url = devServerUrl(serverUrl);
      if (!server_url) return Promise.reject(INVALID_SERVER_URL);
    }
    localStorage.setItem(DEV_CONNECTION_KEY, JSON.stringify({ mode, server_url }));
    return Promise.resolve(browserConnection());
  }
  return invoke<ConnectionInfo>('set_mode', { mode, serverUrl });
}

/** Lưu token thiết bị: sau khi thiết lập (máy chính) và sau khi ghép nối (quầy phụ). */
export function saveDeviceCredentials(
  deviceToken: string,
  deviceId: string,
  storeId: string,
): Promise<void> {
  if (!isTauri()) {
    const creds: DevCredentials = {
      device_token: deviceToken,
      device_id: deviceId,
      store_id: storeId,
    };
    localStorage.setItem(DEV_CREDENTIALS_KEY, JSON.stringify(creds));
    return Promise.resolve();
  }
  return invoke<void>('save_device_credentials', { deviceToken, deviceId, storeId });
}

/** Xoá token khi thiết bị bị thu hồi; giữ chế độ và địa chỉ máy chính. */
export function clearDeviceCredentials(): Promise<void> {
  if (!isTauri()) {
    localStorage.removeItem(DEV_CREDENTIALS_KEY);
    return Promise.resolve();
  }
  return invoke<void>('clear_device_credentials');
}

/** Chỉ ở quầy phụ: xoá token, địa chỉ máy chính và chế độ (về màn chọn chế độ). */
export function forgetServer(): Promise<ConnectionInfo> {
  if (!isTauri()) {
    localStorage.removeItem(DEV_CONNECTION_KEY);
    localStorage.removeItem(DEV_CREDENTIALS_KEY);
    return Promise.resolve({ ...browserConnection(), mode: null, base_url: null });
  }
  return invoke<ConnectionInfo>('forget_server');
}

/** Tìm máy chính qua mDNS được không (chỉ ứng dụng desktop). */
export function canDiscover(): boolean {
  return isTauri();
}

/** Máy chính trong LAN tìm thấy trong `timeoutMs` (vỏ kẹp vào 500..10 000); trình duyệt: rỗng. */
export function discoverServers(timeoutMs: number): Promise<DiscoveredServer[]> {
  if (!isTauri()) return Promise.resolve([]);
  return invoke<DiscoveredServer[]>('discover_servers', { timeoutMs });
}

/** Quầy phụ: tìm lại máy chính cùng cửa hàng khi IP đổi (N12); trình duyệt: như cũ. */
export function rediscoverServer(): Promise<ConnectionInfo> {
  if (!isTauri()) return Promise.resolve(browserConnection());
  return invoke<ConnectionInfo>('rediscover_server');
}

/** Tên mặc định của thiết bị khi ghép nối (tên máy của hệ điều hành). */
export function deviceHostname(): Promise<string> {
  if (!isTauri()) return Promise.resolve(vi.connection.browserDeviceName);
  return invoke<string>('device_hostname');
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
