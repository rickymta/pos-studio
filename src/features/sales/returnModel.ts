import { baseQtyMilli } from '@/features/purchasing/purchaseModel';
import type { components } from '@/lib/api/schema';

export type Invoice = components['schemas']['InvoiceDto'];
export type InvoiceLine = components['schemas']['InvoiceLineDto'];
export type InvoicePage = components['schemas']['InvoicePage'];
export type InvoiceStatus = components['schemas']['InvoiceStatusDto'];
export type SaleReturn = components['schemas']['SaleReturnDto'];
export type SaleReturnPage = components['schemas']['SaleReturnPage'];
export type SaleRefundMethod = components['schemas']['SaleRefundMethodDto'];
export type CreateSaleReturn = components['schemas']['CreateSaleReturnRequest'];

type SoldLine = Pick<
  InvoiceLine,
  'net_total' | 'qty_milli' | 'returned_qty_milli' | 'returned_amount'
>;

/** Số còn trả được của dòng hoá đơn (theo đơn vị của dòng × 1000). */
export function returnable(line: Pick<InvoiceLine, 'qty_milli' | 'returned_qty_milli'>): number {
  return Math.max(line.qty_milli - line.returned_qty_milli, 0);
}

/** Chia làm tròn nửa lên (xa 0), giống `round_div` của máy chính. */
function roundDiv(num: number, den: number): number {
  const n = BigInt(Math.abs(num));
  const d = BigInt(Math.abs(den));
  const q = Number((2n * n + d) / (2n * d));
  return num < 0 !== den < 0 ? -q : q;
}

/**
 * Tiền hoàn khi trả `q` của dòng, giống backend: trả hết phần còn lại thì ra đúng phần tiền còn
 * lại (`net_total − returned_amount`), không thì `round(net_total × q / qty)` chặn trong phần còn
 * lại.
 */
export function refundAmount(line: SoldLine, q: number): number {
  if (q <= 0) return 0;
  const left = Math.max(line.net_total - line.returned_amount, 0);
  if (q === returnable(line)) return left;
  return Math.min(Math.max(roundDiv(line.net_total * q, line.qty_milli), 0), left);
}

export type ReturnQtyError = 'over' | 'notDivisible';

/** Lỗi số lượng trả của một dòng (0 là không trả dòng đó, hợp lệ). */
export function returnQtyError(
  line: Pick<InvoiceLine, 'qty_milli' | 'returned_qty_milli' | 'factor_milli'>,
  q: number,
): ReturnQtyError | undefined {
  if (q <= 0) return undefined;
  if (q > returnable(line)) return 'over';
  if (baseQtyMilli(q, line.factor_milli) === null) return 'notDivisible';
  return undefined;
}

/** Ngày hôm nay theo giờ máy, `YYYY-MM-DD` (bộ lọc ngày của máy chính cũng theo giờ máy). */
export function todayLocal(now: Date = new Date()): string {
  const mm = String(now.getMonth() + 1).padStart(2, '0');
  const dd = String(now.getDate()).padStart(2, '0');
  return `${now.getFullYear()}-${mm}-${dd}`;
}

/** Mã hoá đơn gõ / quét: bỏ khoảng trắng, chữ hoa (`hd000001` → `HD000001`). */
export function normalizeInvoiceCode(s: string): string {
  return s.trim().toUpperCase();
}
