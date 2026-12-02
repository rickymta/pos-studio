// Kiểu và phép tính nhỏ dùng chung cho Tổng quan và trang Báo cáo.
import type { BarDatum } from '@/components/charts/BarChart';
import type { components } from '@/lib/api/schema';

export type Overview = components['schemas']['OverviewDto'];
export type OverviewDay = components['schemas']['OverviewDayDto'];
export type SalesTotals = components['schemas']['SalesTotalsDto'];

/** Thay đổi phần trăm so với kỳ trước; kỳ trước bằng 0 thì không so được (`null`). */
export function pctChange(current: number, previous: number): number | null {
  if (previous === 0) return null;
  return ((current - previous) / Math.abs(previous)) * 100;
}

/** `12.5` → `+12,5%`, `-3` → `-3%`, `0` → `0%` (một chữ số thập phân, dấu phẩy). */
export function formatPct(p: number): string {
  const rounded = Math.round(p * 10) / 10;
  const sign = rounded > 0 ? '+' : rounded < 0 ? '-' : '';
  const text = Math.abs(rounded).toFixed(1).replace(/\.0$/, '').replace('.', ',');
  return `${sign}${text}%`;
}

/** Tỉ suất lợi nhuận / doanh thu thuần (không dấu `+`); thuần bằng 0 → `null`. */
export function marginPct(profit: number, net: number): string | null {
  if (net === 0) return null;
  return formatPct((profit / net) * 100).replace(/^\+/, '');
}

/** Cột biểu đồ 30 ngày: doanh thu thuần theo ngày. */
export function overviewSeries(days: readonly OverviewDay[]): BarDatum[] {
  return days.map((d) => ({ label: d.period.label, value: d.net }));
}
