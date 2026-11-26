import type { components } from '@/lib/api/schema';

export type Stocktake = components['schemas']['StocktakeDto'];
export type StocktakeLine = components['schemas']['StocktakeLineDto'];
export type StocktakePage = components['schemas']['StocktakePage'];
export type StocktakeStatus = components['schemas']['StocktakeStatusDto'];
export type ScanStocktake = components['schemas']['ScanStocktakeRequest'];
export type CreateStocktake = components['schemas']['CreateStocktakeRequest'];

export type LineFilter = 'all' | 'uncounted' | 'counted' | 'diff';

/** Lọc dòng phiếu kiểm: chưa đếm / đã đếm / đã đếm và lệch. */
export function matchesFilter(l: StocktakeLine, f: LineFilter): boolean {
  const counted = l.counted_qty_milli != null;
  if (f === 'uncounted') return !counted;
  if (f === 'counted') return counted;
  if (f === 'diff') return counted && (l.diff_milli ?? 0) !== 0;
  return true;
}

/** Số dòng đã đếm có chênh lệch (sẽ được điều chỉnh khi cân bằng). */
export function diffLineCount(lines: StocktakeLine[]): number {
  return lines.filter((l) => matchesFilter(l, 'diff')).length;
}
