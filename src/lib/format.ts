function group(digits: string): string {
  return digits.replace(/\B(?=(\d{3})+(?!\d))/g, '.');
}

/** `1234000` → `1.234.000đ`. */
export function formatVnd(n: number): string {
  const sign = n < 0 ? '-' : '';
  return `${sign}${group(String(Math.abs(Math.round(n))))}đ`;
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
