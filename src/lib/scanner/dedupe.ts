/** Cửa sổ chống trùng mặc định: camera đọc một mã nhiều lần mỗi giây (RF5). */
export const DEDUPE_WINDOW_MS = 1500;

/**
 * Bộ lọc mã trùng của quét liên tục: gọi `(code)` trả `false` khi `code` trùng mã vừa nhận trong
 * cửa sổ, mã khác hoặc cùng mã sau cửa sổ thì nhận (và bắt đầu cửa sổ mới). `arm(code)` bắt đầu
 * lại cửa sổ cho `code` từ **bây giờ**: gọi khi xử lý xong mã (vd. POST quét đã trả về), để món
 * hàng còn nằm trước camera không bị tính lần nữa khi xử lý mất lâu hơn cửa sổ.
 */
export interface Deduper {
  (code: string): boolean;
  arm(code: string): void;
}

export function createDeduper(
  windowMs: number = DEDUPE_WINDOW_MS,
  now: () => number = Date.now,
): Deduper {
  let last: string | null = null;
  let at = 0;
  const arm = (code: string) => {
    last = code;
    at = now();
  };
  const accept = (code: string) => {
    if (code === last && now() - at < windowMs) return false;
    arm(code);
    return true;
  };
  return Object.assign(accept, { arm });
}
