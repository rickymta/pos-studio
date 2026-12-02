import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';

export type DeviceMode = 'main' | 'counter' | 'mobile';

/** Nơi giao diện đang chạy: vỏ desktop, vỏ Android / iOS, hay trình duyệt (dev, N15). */
export type Platform = 'desktop' | 'android' | 'ios' | 'browser';

/** Thiết bị khách của máy chính (quầy phụ, điện thoại): ghép nối, không thiết lập cửa hàng. */
export function isClientMode(mode: DeviceMode | null | undefined): boolean {
  return mode === 'counter' || mode === 'mobile';
}

export interface ConnectionInfo {
  mode: DeviceMode | null;
  base_url: string | null;
  app_version: string;
  /**
   * `PORT_IN_USE` hoặc `SERVER_START_FAILED` khi máy chủ nhúng không chạy được;
   * `ANOTHER_MAIN_RUNNING` / `MAIN_SUPERSEDED` khi chặn hai máy chính (M7).
   */
  error?: string | null;
  /** Địa chỉ máy chính kia khi `error` là `ANOTHER_MAIN_RUNNING` / `MAIN_SUPERSEDED` (nếu biết). */
  error_url?: string | null;
  /** Token thiết bị do vỏ giữ (`device.json`; trình duyệt: `pos.devCredentials`). */
  device_token?: string | null;
  device_id?: string | null;
  /** Cửa hàng của token (quầy phụ so với `/health` để biết đúng máy chính). */
  store_id?: string | null;
  /** Vỏ desktop / Android (A2); trình duyệt: `browser`. Vỏ không gửi thì đoán theo user agent. */
  platform?: Platform;
}

let shellPlatform: Platform | undefined;

/**
 * Nền tảng hiện tại (A2): trình duyệt là `browser`; trong vỏ Tauri là `platform` vỏ báo ở lần
 * `getConnection` gần nhất. Trước đó (hoặc vỏ không báo) thì đoán theo user agent.
 */
export function currentPlatform(): Platform {
  if (!isTauri()) return 'browser';
  if (shellPlatform) return shellPlatform;
  return /android/i.test(navigator.userAgent) ? 'android' : 'desktop';
}

/** Có camera quét mã của vỏ (plugin barcode-scanner) không: chỉ bản Android. */
export function canScanCamera(): boolean {
  return currentPlatform() === 'android';
}

/** Chế độ mà URL trình duyệt yêu cầu hỏi (`?mode=counter` / `?mode=mobile`), nếu có. */
function askedMode(): 'counter' | 'mobile' | null {
  const m = new URLSearchParams(window.location.search).get('mode');
  return m === 'counter' || m === 'mobile' ? m : null;
}

/**
 * Dùng giao diện điện thoại không: chế độ `mobile`, hoặc chưa chọn chế độ mà đang chạy trên
 * Android / mở bằng `?mode=mobile`. Chọn theo chế độ thiết bị, không theo độ rộng màn hình.
 */
export function wantsMobileUi(info: Pick<ConnectionInfo, 'mode' | 'platform'>): boolean {
  if (info.mode === 'mobile') return true;
  if (info.mode !== null) return false;
  return info.platform === 'android' || (info.platform === 'browser' && askedMode() === 'mobile');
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
// có `?mode=counter` (hiện màn chọn chế độ) hoặc `?mode=mobile` (màn kết nối của điện thoại).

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
  const mode: DeviceMode | null = conn ? conn.mode : askedMode() ? null : 'main';
  return {
    mode,
    base_url: mode === 'main' ? devApiUrl() : mode ? (conn?.server_url ?? null) : null,
    app_version: 'dev',
    device_token: creds?.device_token ?? null,
    device_id: creds?.device_id ?? null,
    store_id: creds?.store_id ?? null,
    platform: 'browser',
  };
}

/** Ghi nhớ `platform` của vỏ cho `currentPlatform()`. */
function remember(info: ConnectionInfo): ConnectionInfo {
  if (isTauri()) shellPlatform = info?.platform;
  return info;
}

export function getConnection(): Promise<ConnectionInfo> {
  if (!isTauri()) return Promise.resolve(browserConnection());
  return invoke<ConnectionInfo>('get_connection').then(remember);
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
  return invoke<ConnectionInfo>('set_mode', { mode, serverUrl }).then(remember);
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

/** Chỉ ở thiết bị khách: xoá token, địa chỉ máy chính và chế độ (về màn chọn chế độ / kết nối). */
export function forgetServer(): Promise<ConnectionInfo> {
  if (!isTauri()) {
    localStorage.removeItem(DEV_CONNECTION_KEY);
    localStorage.removeItem(DEV_CREDENTIALS_KEY);
    return Promise.resolve({ ...browserConnection(), mode: null, base_url: null });
  }
  return invoke<ConnectionInfo>('forget_server').then(remember);
}

/** Tìm máy chính qua mDNS được không (chỉ ứng dụng desktop; Android không có mDNS, A8). */
export function canDiscover(): boolean {
  return currentPlatform() === 'desktop';
}

/** Máy chính trong LAN tìm thấy trong `timeoutMs` (vỏ kẹp vào 500..10 000); ngoài desktop: rỗng. */
export function discoverServers(timeoutMs: number): Promise<DiscoveredServer[]> {
  if (!canDiscover()) return Promise.resolve([]);
  return invoke<DiscoveredServer[]>('discover_servers', { timeoutMs });
}

/** Quầy phụ: tìm lại máy chính cùng cửa hàng khi IP đổi (N12); ngoài desktop: như cũ. */
export function rediscoverServer(): Promise<ConnectionInfo> {
  if (!canDiscover()) return getConnection();
  return invoke<ConnectionInfo>('rediscover_server');
}

/** Tên mặc định của thiết bị khi ghép nối (tên máy của hệ điều hành). */
export function deviceHostname(): Promise<string> {
  if (!isTauri()) {
    const phone = browserConnection().mode === 'mobile' || askedMode() === 'mobile';
    return Promise.resolve(
      phone ? vi.connection.browserPhoneName : vi.connection.browserDeviceName,
    );
  }
  return invoke<string>('device_hostname');
}

// ===== In hoá đơn nhiệt (chỉ có trong ứng dụng desktop) =====

export type ReceiptData = components['schemas']['ReceiptDto'];
export type PrinterConfig = components['schemas']['PrinterConfigDto'];
export type Paper = components['schemas']['PaperDto'];

/** Lý do từ chối khi gọi lệnh in ngoài ứng dụng desktop (trình duyệt, Android). */
export const PRINT_UNAVAILABLE = 'PRINT_UNAVAILABLE';

/** Mã lỗi các lệnh in từ chối. */
export type PrintErrorCode =
  'PRINTER_UNREACHABLE' | 'PRINTER_NOT_FOUND' | 'PRINT_FAILED' | typeof PRINT_UNAVAILABLE;

/** In được không: chỉ ứng dụng desktop gửi được lệnh tới máy in (Android không in, A1). */
export function canPrint(): boolean {
  return currentPlatform() === 'desktop';
}

function printCommand<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  // Từ chối bằng chuỗi mã lỗi, giống lỗi của lệnh Tauri (vỏ Android không có lệnh in).
  if (!canPrint()) return Promise.reject(PRINT_UNAVAILABLE);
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

/** JSON của `GET /shifts/{id}/summary`, truyền nguyên vào lệnh in phiếu chốt ca. */
export type ShiftSummary = components['schemas']['ShiftSummaryDto'];

/** In một bản phiếu chốt ca nhiệt (không mở ngăn kéo). */
export function printShiftClose(summary: ShiftSummary, config: PrinterConfig): Promise<void> {
  return printCommand<void>('print_shift_close', { summary, config });
}

/** Ảnh xem trước phiếu chốt ca nhiệt, PNG base64. */
export function shiftClosePreview(summary: ShiftSummary, paper: Paper): Promise<string> {
  return printCommand<string>('shift_close_preview', { summary, paper });
}

// ===== In trang qua hộp thoại in của hệ điều hành (tem, phiếu A4) =====

/** Có hộp thoại in trang không: trình duyệt và vỏ desktop; điện thoại thì không (A1). */
export function canPrintPage(): boolean {
  const p = currentPlatform();
  return p === 'browser' || p === 'desktop';
}

/**
 * Mở hộp thoại in cho trang hiện tại (T17): vỏ desktop gọi lệnh `print_page`
 * (`Webview::print()`: WebView2 chạy `window.print()`, macOS mở hộp in của WKWebView vốn bỏ qua
 * `window.print()`); trình duyệt gọi `window.print()`; vỏ Android không in (nút in bị ẩn, ở đây
 * không làm gì).
 */
export function printPage(): Promise<void> {
  if (!isTauri()) {
    window.print();
    return Promise.resolve();
  }
  if (!canPrint()) return Promise.resolve();
  return invoke<void>('print_page');
}

// ===== Hộp thoại file và cập nhật (chỉ ứng dụng desktop, M7) =====

/**
 * Có hộp thoại chọn thư mục / file và lưu file của vỏ không: chỉ ứng dụng desktop. Trình duyệt
 * (dev) gõ đường dẫn tay và tải file bằng `<a download>`.
 */
/** Lý do từ chối khi gọi lệnh file ngoài ứng dụng desktop. */
export const FILES_UNAVAILABLE = 'FILES_UNAVAILABLE';

export function canPickFiles(): boolean {
  return currentPlatform() === 'desktop';
}

/** Chọn một thư mục (thư mục sao lưu); huỷ hoặc ngoài desktop → `null`. */
export function pickFolder(title: string): Promise<string | null> {
  if (!canPickFiles()) return Promise.resolve(null);
  return invoke<string | null>('pick_folder', { title });
}

/** Chọn một gói sao lưu `*.posbak`; huỷ hoặc ngoài desktop → `null`. */
export function pickBackupFile(): Promise<string | null> {
  if (!canPickFiles()) return Promise.resolve(null);
  return invoke<string | null>('pick_backup_file');
}

/**
 * Lưu byte thành file qua hộp thoại lưu của vỏ (V16): thân là byte thô, tên gợi ý trong header
 * `x-file-name` (URI-encoded, vỏ làm sạch). Trả đường dẫn đã lưu; huỷ → `null`.
 */
export function saveFile(bytes: Uint8Array, name: string): Promise<string | null> {
  if (!canPickFiles()) return Promise.reject(FILES_UNAVAILABLE);
  return invoke<string | null>('save_file', bytes, {
    headers: { 'x-file-name': encodeURIComponent(name) },
  });
}

/** Bản mới trên nơi phát hành. */
export interface AvailableUpdate {
  version: string;
  /** `pub_date` của `latest.json` (nguyên văn). */
  date: string | null;
  notes: string | null;
}

/** Kết quả kiểm cập nhật của vỏ. */
export interface UpdateInfo {
  /** `false`: bản dựng chưa cấu hình tự cập nhật (cài bản mới bằng tay). */
  enabled: boolean;
  current_version: string;
  available: AvailableUpdate | null;
  /** Lỗi khi kiểm (mạng, chữ ký, `latest.json` hỏng). */
  error: string | null;
}

/** Tiến độ tải bản cập nhật (sự kiện `update-progress` của vỏ). */
export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

/** Mã lỗi `installUpdate`: bản dựng chưa cấu hình tự cập nhật. */
export const UPDATER_DISABLED = 'UPDATER_DISABLED';

/** Kiểm bản mới (chỉ desktop; nơi khác: `enabled: false`, không gọi gì). */
export function checkUpdate(): Promise<UpdateInfo> {
  if (!canPickFiles()) {
    return Promise.resolve({
      enabled: false,
      current_version: '',
      available: null,
      error: null,
    });
  }
  return invoke<UpdateInfo>('check_update');
}

/**
 * Tải và cài bản mới. Máy chính: vỏ sao lưu trước, tắt server rồi cài; Windows: trình cài chạy và
 * ứng dụng thoát. Từ chối với `UPDATER_DISABLED`, `NO_UPDATE`, `BACKUP_FAILED: …` hoặc lỗi tải.
 */
export function installUpdate(): Promise<void> {
  if (!canPickFiles()) return Promise.reject(UPDATER_DISABLED);
  return invoke<void>('install_update');
}

/** Nghe tiến độ tải bản cập nhật; trả hàm huỷ nghe. */
export async function onUpdateProgress(cb: (p: UpdateProgress) => void): Promise<() => void> {
  if (!canPickFiles()) return () => {};
  return listen<UpdateProgress>('update-progress', (e) => cb(e.payload));
}

// ===== Máy dự phòng (chỉ quầy phụ trên ứng dụng desktop, M7) =====

/** Trạng thái `Replicator` của vỏ (`ReplicaRunState` của `pos-api`). */
export type ReplicaRunState =
  | { kind: 'idle' }
  | { kind: 'not_standby' }
  | { kind: 'connecting' }
  | { kind: 'snapshot'; received: number; total: number }
  | { kind: 'streaming' }
  | { kind: 'paused'; code: string };

/** Tóm tắt bản sao trên đĩa của máy này. */
export interface ReplicaSummary {
  store_id: string | null;
  store_name: string | null;
  last_seq: number;
  /** Lần áp lô / cài ảnh chụp gần nhất (UTC ISO 8601): dữ liệu của bản sao tới lúc này. */
  applied_at: string;
  source_url: string | null;
  /**
   * Bản sao đã được nâng nhưng chưa dời xong vào thư mục máy chính (lần nâng trước lỗi giữa
   * chừng): "Nâng làm máy chính" lần nữa sẽ làm tiếp các bước còn lại.
   */
  promoted?: boolean;
}

/** Trạng thái máy dự phòng của vỏ (`standby_status`). */
export interface StandbyInfo {
  state: ReplicaRunState;
  last_seq: number | null;
  head_seq: number | null;
  applied_at: string | null;
  store_id: string | null;
  /** Lỗi gần nhất (mạng, áp lô…); xoá khi nối lại được. */
  error: string | null;
  snapshots: number;
  /** Bản sao trên đĩa; có cả khi `Replicator` không chạy (máy chính đã chết). `null`: chưa có. */
  replica: ReplicaSummary | null;
}

/** Lý do từ chối khi gọi lệnh máy dự phòng ngoài ứng dụng desktop. */
export const STANDBY_UNAVAILABLE = 'STANDBY_UNAVAILABLE';

/** Có máy dự phòng trong vỏ không: chỉ ứng dụng desktop (trình duyệt, Android: không). */
export function canStandby(): boolean {
  return currentPlatform() === 'desktop';
}

const IDLE_STANDBY: StandbyInfo = {
  state: { kind: 'idle' },
  last_seq: null,
  head_seq: null,
  applied_at: null,
  store_id: null,
  error: null,
  snapshots: 0,
  replica: null,
};

/** Trạng thái máy dự phòng (ngoài desktop: không chạy, không có bản sao). */
export function standbyStatus(): Promise<StandbyInfo> {
  if (!canStandby()) return Promise.resolve(IDLE_STANDBY);
  return invoke<StandbyInfo>('standby_status');
}

/** Vừa được chỉ định / bỏ chỉ định (`settings.changed` id `standby`): vỏ nối lại ngay. */
export function standbyRefresh(): Promise<void> {
  if (!canStandby()) return Promise.resolve();
  return invoke<void>('standby_refresh');
}

/**
 * Nâng máy dự phòng này làm máy chính (V11): tài khoản chủ kiểm trên chính bản sao, tên cửa hàng
 * gõ lại phải khớp. Từ chối với mã `NO_REPLICA`, `CONFIRM_MISMATCH`, `MAIN_STILL_RUNNING`,
 * `INVALID_CREDENTIALS`, `PERMISSION_DENIED`, `NOT_COUNTER`, `PROMOTE_FAILED`, …
 */
export function promoteStandby(
  username: string,
  password: string,
  confirmStoreName: string,
): Promise<ConnectionInfo> {
  if (!canStandby()) return Promise.reject(STANDBY_UNAVAILABLE);
  return invoke<ConnectionInfo>('promote_standby', {
    username,
    password,
    confirmStoreName,
  }).then(remember);
}

/**
 * Máy chính đã bị máy chính mới thay (`MAIN_SUPERSEDED`): vỏ cất dữ liệu cũ, bỏ token, về màn
 * chọn chế độ. Từ chối với `NOT_SUPERSEDED` / `DEMOTE_FAILED`.
 */
export function demoteToCounter(): Promise<ConnectionInfo> {
  if (!canStandby()) return Promise.reject(STANDBY_UNAVAILABLE);
  return invoke<ConnectionInfo>('demote_to_counter').then(remember);
}
