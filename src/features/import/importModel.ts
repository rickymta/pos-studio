import type { QueryClient } from '@tanstack/react-query';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';

export type ImportReport = components['schemas']['ImportReportDto'];
export type ImportIssue = components['schemas']['ImportIssueDto'];
export type ImportCounts = components['schemas']['ImportCountsDto'];

/** Thứ tự hiển thị các dòng tóm tắt. */
export const COUNT_KEYS = [
  'products_created',
  'products_updated',
  'industries_created',
  'categories_created',
  'suppliers_created',
  'suppliers_updated',
  'opening_stock_rows',
  'opening_debt_rows',
] as const satisfies readonly (keyof ImportCounts)[];

/** Tóm tắt một dòng cho toast: chỉ các mục khác 0. */
export function summarize(counts: ImportCounts): string {
  const parts = COUNT_KEYS.filter((k) => counts[k] > 0).map(
    (k) => `${vi.import.counts[k]} ${counts[k]}`,
  );
  return parts.length > 0 ? parts.join(', ') : vi.import.nothing;
}

/** Các sheet có lỗi, theo thứ tự xuất hiện. */
export function issueSheets(errors: ImportIssue[]): string[] {
  return [...new Set(errors.map((e) => e.sheet))];
}

/** Query cần làm mới sau khi nhập: hàng hoá, nhóm hàng, NCC, tồn kho. */
const IMPORTED_KEYS = [
  'products',
  'product',
  'product-picker',
  'barcode',
  'industries',
  'categories',
  'suppliers',
  'supplier-debt',
  'stock',
  'stock-lots',
  'stock-ledger',
];

export function invalidateImported(qc: QueryClient): void {
  for (const k of IMPORTED_KEYS) void qc.invalidateQueries({ queryKey: [k] });
}
