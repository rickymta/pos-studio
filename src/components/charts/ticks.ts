// Vạch chia trục cho biểu đồ SVG tự vẽ (T12).

/** Bước "đẹp" theo bội của 10ⁿ (2,5 cho trục tiền kiểu 250 N, 500 N, 750 N…). */
const NICE = [1, 2, 2.5, 5, 10];

/**
 * Các vạch chia đều phủ `[min, max]`, luôn gồm 0, bước 1 / 2 / 2,5 / 5 × 10ⁿ, khoảng `count`
 * khoảng chia. Chịu được số âm, `min > max` và toàn số 0 (không NaN).
 */
export function niceTicks(min: number, max: number, count = 5): number[] {
  let lo = Math.min(min, max, 0);
  let hi = Math.max(min, max, 0);
  if (!Number.isFinite(lo) || !Number.isFinite(hi)) return [0, 1];
  if (lo === hi) hi = lo + 1;
  const raw = (hi - lo) / Math.max(1, count);
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = mag * NICE.find((n) => n * mag >= raw - 1e-12)!;
  lo = Math.floor(lo / step) * step;
  hi = Math.ceil(hi / step) * step;
  const out: number[] = [];
  for (let i = 0, v = lo; v <= hi + step / 2; i++, v = lo + i * step) {
    // Làm tròn sai số dấu phẩy động (0.30000000000000004).
    out.push(Number((Math.round(v / step) * step).toPrecision(12)));
  }
  return out.map((v) => (Object.is(v, -0) ? 0 : v));
}
