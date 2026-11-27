// Quét mã bằng camera qua `tauri-plugin-barcode-scanner` (chỉ bản Android, A5). Plugin được
// import động, nên bản desktop / trình duyệt không bao giờ gọi lệnh của plugin.
import type * as BarcodeScanner from '@tauri-apps/plugin-barcode-scanner';
import type { Format } from '@tauri-apps/plugin-barcode-scanner';

type Plugin = typeof BarcodeScanner;

let pluginPromise: Promise<Plugin> | null = null;
function plugin(): Promise<Plugin> {
  pluginPromise ??= import('@tauri-apps/plugin-barcode-scanner');
  return pluginPromise;
}

/** Mã hàng bán lẻ (EAN-13, EAN-8, UPC-A, UPC-E), Code 128 và QR ghép nối (spec 9.3). */
export const SCAN_FORMATS = [
  'EAN_13',
  'EAN_8',
  'UPC_A',
  'UPC_E',
  'CODE_128',
  'QR_CODE',
] as const satisfies readonly `${Format}`[];

export type CameraPermission = 'granted' | 'denied' | 'prompt';

function toPermission(state: string): CameraPermission {
  if (state === 'granted' || state === 'denied') return state;
  return 'prompt';
}

/** Quyền camera hiện tại (`prompt-with-rationale` coi như `prompt`). */
export async function cameraPermission(): Promise<CameraPermission> {
  return toPermission(await (await plugin()).checkPermissions());
}

/** Xin quyền camera; trả quyền sau khi người dùng trả lời. */
export async function requestCamera(): Promise<CameraPermission> {
  return toPermission(await (await plugin()).requestPermissions());
}

/** Mở trang cài đặt của ứng dụng (người dùng đã từ chối quyền camera). */
export async function openAppSettings(): Promise<void> {
  await (await plugin()).openAppSettings();
}

// ===== Lớp `html.scanning` =====
// Camera vẽ **sau** webview nên trong lúc quét nền trang phải trong suốt (`index.css`). Đếm số
// nơi đang giữ lớp: `CameraScanner` giữ suốt lúc mở để giữa hai lần quét liên tục không nhấp nháy.

let holds = 0;

/** Bật nền trong suốt; hàm trả về gỡ đúng một lần. */
export function holdScanning(): () => void {
  holds += 1;
  document.documentElement.classList.add('scanning');
  let released = false;
  return () => {
    if (released) return;
    released = true;
    holds = Math.max(0, holds - 1);
    if (holds === 0) document.documentElement.classList.remove('scanning');
  };
}

// ===== Một lần quét =====

let abortCurrent: (() => void) | null = null;

/** Plugin từ chối bằng `"cancelled"` khi lần quét bị huỷ. */
function isCancelled(e: unknown): boolean {
  const msg = typeof e === 'string' ? e : e instanceof Error ? e.message : '';
  return msg.toLowerCase().includes('cancel');
}

/**
 * Quét một mã (`windowed: true`, chỉ [`SCAN_FORMATS`]); `null` khi bị huỷ (`cancelScan`, hoặc
 * plugin báo huỷ). Lỗi khác của plugin được ném lại. Mọi đường ra đều gỡ `html.scanning`; ra
 * khi plugin còn đang quét (bị huỷ từ ngoài, lỗi) thì gọi `cancel()` để camera tắt (RF5).
 */
export async function scanOnce(): Promise<string | null> {
  abortCurrent?.();
  let aborted = false;
  let onAbort: () => void = () => {};
  const abort = new Promise<null>((resolve) => {
    onAbort = () => {
      aborted = true;
      resolve(null);
    };
  });
  const self = onAbort;
  abortCurrent = self;
  const release = holdScanning();
  let p: Plugin | undefined;
  // Camera có thể còn bật: bị huỷ từ ngoài khi plugin chưa trả, hoặc plugin báo lỗi.
  let mayBeRunning = false;
  try {
    p = await plugin();
    // Bị huỷ trong lúc nạp plugin: không mở camera nữa.
    if (aborted) return null;
    mayBeRunning = true;
    const scanned = p.scan({ windowed: true, formats: [...SCAN_FORMATS] as Format[] });
    // Lỗi của lần quét bị bỏ dở không được thành "unhandled rejection".
    scanned.catch(() => {});
    const res = await Promise.race([scanned, abort]);
    if (res) mayBeRunning = false;
    return res ? res.content : null;
  } catch (e) {
    if (isCancelled(e)) {
      mayBeRunning = false;
      return null;
    }
    throw e;
  } finally {
    if (abortCurrent === self) abortCurrent = null;
    release();
    if (mayBeRunning) await p?.cancel().catch(() => {});
  }
}

/** Huỷ lần quét đang chạy (nếu có): `scanOnce` trả `null`, camera tắt. */
export function cancelScan(): void {
  abortCurrent?.();
}
