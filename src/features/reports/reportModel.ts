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

export type ReportTab = 'sales' | 'profit' | 'products' | 'movement' | 'debts' | 'shifts';

/** Tab của trang Báo cáo và quyền cần có (đủ mọi quyền trong mảng, T6). */
export const REPORT_TABS: { key: ReportTab; perms: string[] }[] = [
  { key: 'sales', perms: ['report.sales'] },
  { key: 'profit', perms: ['report.sales', 'report.profit'] },
  { key: 'products', perms: ['report.sales'] },
  { key: 'movement', perms: ['product.view'] },
  { key: 'debts', perms: ['partner.view'] },
  { key: 'shifts', perms: ['cash.view_all_shifts'] },
];

/** Quyền để thấy mục "Báo cáo" (có một là đủ). */
export const REPORT_NAV_PERMS = [
  'report.sales',
  'product.view',
  'partner.view',
  'cash.view_all_shifts',
];

export type SalesReport = components['schemas']['SalesReportDto'];
export type PeriodRow = components['schemas']['PeriodRowDto'];
export type PartyRow = components['schemas']['PartyRowDto'];
export type ProductsReport = components['schemas']['ProductsReportDto'];
export type ProductRow = components['schemas']['ProductRowDto'];
export type MovementReport = components['schemas']['MovementReportDto'];
export type MovementRow = components['schemas']['MovementRowDto'];
export type Qv = components['schemas']['QvDto'];
export type DebtReport = components['schemas']['DebtReportDto'];
export type ShiftReport = components['schemas']['ShiftReportDto'];

/** Tỉ suất theo phần vạn (`margin_bp`): `2050` → `20,5%`. */
export function formatBp(bp: number): string {
  return formatPct(bp / 100).replace(/^\+/, '');
}

/** Doanh thu trung bình một hoá đơn (làm tròn đồng); chưa có hoá đơn → `null`. */
export function avgPerInvoice(t: Pick<SalesTotals, 'sales' | 'invoice_count'>): number | null {
  return t.invoice_count > 0 ? Math.round(t.sales / t.invoice_count) : null;
}

/** Cột biểu đồ theo kỳ: doanh thu thuần, kèm lợi nhuận khi `withProfit` (và DTO có trường). */
export function salesSeries(rows: readonly PeriodRow[], withProfit = false): BarDatum[] {
  return rows.map((r) => ({
    label: r.period.label,
    value: r.totals.net,
    value2: withProfit ? (r.totals.profit ?? null) : null,
  }));
}

/** Tên file Excel dự phòng (khi không đọc được `Content-Disposition`), đặt như máy chính. */
export function reportFileName(kind: string, from: string, to: string): string {
  return `${kind}_${from}_${to}.xlsx`;
}

/** Cột biểu đồ 30 ngày: doanh thu thuần theo ngày. */
export function overviewSeries(days: readonly OverviewDay[]): BarDatum[] {
  return days.map((d) => ({ label: d.period.label, value: d.net }));
}
