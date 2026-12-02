function group(digits: string): string {
  return digits.replace(/\B(?=(\d{3})+(?!\d))/g, '.');
}

/** `1234000` → `1.234.000đ`. */
export function formatVnd(n: number): string {
  const sign = n < 0 ? '-' : '';
  return `${sign}${group(String(Math.abs(Math.round(n))))}đ`;
}

/** Số tới 2 chữ số thập phân, dấu phẩy thập phân, bỏ số 0 thừa: `1.25` → `1,25`. */
function shortNumber(n: number): string {
  const [whole, frac = ''] = (Math.round(n * 100) / 100).toFixed(2).split('.');
  const f = frac.replace(/0+$/, '');
  return group(whole!) + (f ? `,${f}` : '');
}

const SHORT_UNITS: readonly [number, string][] = [
  [1e9, ' tỷ'],
  [1e6, ' tr'],
  [1e3, ' N'],
];

/**
 * Tiền rút gọn cho trục biểu đồ: `1.250.000` → `1,25 tr`, `3.400.000.000` → `3,4 tỷ`,
 * `850.000` → `850 N`; dưới 1.000 giữ nguyên số.
 */
export function formatVndShort(n: number): string {
  const a = Math.abs(n);
  // Làm tròn trước rồi mới chọn đơn vị: 999.999 → `1 tr` (không phải `1.000 N`).
  for (const [unit, suffix] of SHORT_UNITS) {
    const r = Math.round((a / unit) * 100) / 100;
    if (r >= 1) return `${n < 0 ? '-' : ''}${shortNumber(r)}${suffix}`;
  }
  const r = Math.round(a * 100) / 100;
  return `${n < 0 && r > 0 ? '-' : ''}${shortNumber(r)}`;
}

/** Số lượng theo phần nghìn: `1234, "kg"` → `1,234 kg`; `5000, "chai"` → `5 chai`. */
export function formatQty(milli: number, unit: string): string {
  const sign = milli < 0 ? '-' : '';
  const abs = Math.abs(Math.round(milli));
  const whole = Math.floor(abs / 1000);
  const frac = String(abs % 1000)
    .padStart(3, '0')
    .replace(/0+$/, '');
  const num = group(String(whole)) + (frac ? `,${frac}` : '');
  return `${sign}${num} ${unit}`;
}

/** Một đơn vị hiển thị tồn: tên và số phần nghìn đơn vị cơ bản trong một đơn vị đó. */
export interface QtyUnit {
  name: string;
  factor_milli: number;
}

/**
 * Tồn theo đơn vị lớn kèm lẻ: `234000, [thùng 24000, chai 1000]` → `9 thùng 18 chai`.
 * Đơn vị nhỏ nhất nhận phần còn lại (có thể lẻ thập phân); số âm có dấu trừ ở đầu.
 */
export function formatStockQty(qtyMilli: number, units: readonly QtyUnit[]): string {
  const sorted = [...units]
    .filter((u) => u.factor_milli > 0)
    .sort((a, b) => b.factor_milli - a.factor_milli)
    .filter((u, i, arr) => i === 0 || arr[i - 1]!.factor_milli !== u.factor_milli);
  if (sorted.length === 0) return formatQty(qtyMilli, '').trim();
  const sign = qtyMilli < 0 ? '-' : '';
  let rest = Math.abs(Math.round(qtyMilli));
  const parts: string[] = [];
  sorted.forEach((u, i) => {
    if (i === sorted.length - 1) {
      // Phần còn lại theo đơn vị nhỏ nhất, làm tròn tới phần nghìn của đơn vị đó.
      const milli = Math.round((rest * 1000) / u.factor_milli);
      if (milli > 0 || parts.length === 0) parts.push(formatQty(milli, u.name));
      return;
    }
    const n = Math.floor(rest / u.factor_milli);
    if (n > 0) {
      parts.push(formatQty(n * 1000, u.name));
      rest -= n * u.factor_milli;
    }
  });
  return sign + parts.join(' ');
}

/** `1500` → `1,5`; `2000` → `2` (không có dấu phân cách hàng nghìn, gõ lại được). */
export function milliToText(milli: number): string {
  const sign = milli < 0 ? '-' : '';
  const abs = Math.abs(Math.round(milli));
  const whole = Math.floor(abs / 1000);
  const frac = String(abs % 1000)
    .padStart(3, '0')
    .replace(/0+$/, '');
  return sign + (frac ? `${whole},${frac}` : String(whole));
}

/** Chấp nhận `1.234.000`, `1234000`, `1,234,000`; không hợp lệ → `null`. */
export function parseVnd(s: string): number | null {
  const t = s.trim().replace(/đ$/i, '').trim();
  if (!/^\d{1,3}([.,]\d{3})+$|^\d+$/.test(t)) return null;
  const n = Number(t.replace(/[.,]/g, ''));
  return Number.isSafeInteger(n) ? n : null;
}

/** ISO-8601 → `dd/MM/yyyy` theo giờ máy. */
export function formatDate(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  const dd = String(d.getDate()).padStart(2, '0');
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  return `${dd}/${mm}/${d.getFullYear()}`;
}

/** ISO-8601 → `dd/MM/yyyy HH:mm` theo giờ máy. */
export function formatDateTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  const hh = String(d.getHours()).padStart(2, '0');
  const mi = String(d.getMinutes()).padStart(2, '0');
  return `${formatDate(iso)} ${hh}:${mi}`;
}
