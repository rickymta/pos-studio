/** Cửa sổ chống trùng mặc định: camera đọc một mã nhiều lần mỗi giây (RF5). */
export const DEDUPE_WINDOW_MS = 1500;

/**
 * Bộ lọc mã trùng của quét liên tục: trả `false` khi `code` trùng mã vừa nhận trong `windowMs`
 * (tính từ lần nhận được chấp nhận). Mã khác, hoặc cùng mã sau cửa sổ, thì nhận.
 */
export function createDeduper(
  windowMs: number = DEDUPE_WINDOW_MS,
  now: () => number = Date.now,
): (code: string) => boolean {
  let last: string | null = null;
  let at = 0;
  return (code) => {
    const t = now();
    if (code === last && t - at < windowMs) return false;
    last = code;
    at = t;
    return true;
  };
}
