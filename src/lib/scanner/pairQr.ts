import { normalizeServerInput } from '@/features/connect/connectModel';

/** Nội dung QR ghép nối trên hộp "Thêm thiết bị" của máy chính (A9). */
export interface PairQr {
  storeId: string;
  /** Mã ghép nối 6 chữ số. */
  code: string;
  /** Địa chỉ máy chính (`http://ip:cổng`), theo thứ tự trong QR. */
  urls: string[];
}

export const PAIR_QR_PREFIX = 'posstudio://pair?';
const PAIR_QR_VERSION = '1';

/** Chuỗi có dạng QR ghép nối không (để ô nhập tay chuyển sang luồng QR). */
export function looksLikePairQr(text: string): boolean {
  return text.trim().toLowerCase().startsWith('posstudio://');
}

/**
 * Đọc `posstudio://pair?v=1&s=<store_id>&c=<mã>&u=<url>…`. Phiên bản lạ, mã không đủ 6 chữ số,
 * thiếu cửa hàng hay không còn địa chỉ hợp lệ nào → `null` (RF4).
 */
export function parsePairQr(text: string): PairQr | null {
  const raw = text.trim();
  if (!raw.startsWith(PAIR_QR_PREFIX)) return null;
  const q = new URLSearchParams(raw.slice(PAIR_QR_PREFIX.length));
  if (q.get('v') !== PAIR_QR_VERSION) return null;
  const storeId = (q.get('s') ?? '').trim();
  const code = q.get('c') ?? '';
  if (!storeId || !/^\d{6}$/.test(code)) return null;
  const urls: string[] = [];
  for (const u of q.getAll('u')) {
    const url = normalizeServerInput(u);
    if (url && !urls.includes(url)) urls.push(url);
  }
  return urls.length > 0 ? { storeId, code, urls } : null;
}
