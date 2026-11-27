import type { components } from '@/lib/api/schema';
import type { QtyUnit } from '@/lib/format';

export type StockRow = components['schemas']['StockRowDto'];
export type StockPage = components['schemas']['StockPage'];
export type ExpiringLot = components['schemas']['ExpiringLotDto'];
export type LotStock = components['schemas']['LotStockDto'];
export type LedgerEntry = components['schemas']['LedgerEntryDto'];
export type LedgerPage = components['schemas']['LedgerPage'];

/** Đơn vị hiển thị tồn của một dòng; luôn có đơn vị cơ bản để nhận phần lẻ. */
export function unitsOf(row: Pick<StockRow, 'base_unit' | 'display_units'>): QtyUnit[] {
  const units: QtyUnit[] = [...row.display_units];
  if (!units.some((u) => u.factor_milli === 1000))
    units.push({ name: row.base_unit, factor_milli: 1000 });
  return units;
}

/** Đường dẫn tới chứng từ gốc của một phát sinh (nếu giao diện có trang cho loại đó). */
export function docLink(refType?: string | null, refId?: string | null): string | null {
  if (!refId) return null;
  if (refType === 'purchase_order') return `/purchases/${refId}`;
  // Cả phiếu trả lẫn huỷ phiếu trả đều ghi `ref_type = 'purchase_return'`, `ref_id` = id phiếu trả.
  if (refType === 'purchase_return') return `/purchase-returns/${refId}`;
  if (refType === 'stocktake') return `/stocktakes/${refId}`;
  // Bán / huỷ hoá đơn ghi `ref_type = 'invoice'`; trả / huỷ phiếu trả ghi `'sale_return'`.
  if (refType === 'invoice') return `/invoices/${refId}`;
  if (refType === 'sale_return') return `/sale-returns/${refId}`;
  return null;
}
