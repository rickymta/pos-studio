import type { components } from '@/lib/api/schema';

export type Purchase = components['schemas']['PurchaseDto'];
export type PurchaseLine = components['schemas']['PurchaseLineDto'];
export type PurchasePage = components['schemas']['PurchasePage'];
export type PurchaseSummary = components['schemas']['PurchaseSummaryDto'];
export type PurchaseStatus = components['schemas']['PurchaseStatusDto'];
export type PayMethod = components['schemas']['PayMethodDto'];
export type UpdatePurchaseLine = components['schemas']['UpdatePurchaseLineRequest'];
export type UpdatePurchase = components['schemas']['UpdatePurchaseRequest'];
export type PurchaseReturn = components['schemas']['PurchaseReturnDto'];
export type PurchaseReturnLine = components['schemas']['ReturnLineDto'];
export type PurchaseReturnPage = components['schemas']['PurchaseReturnPage'];
export type CreatePurchaseReturn = components['schemas']['CreatePurchaseReturnRequest'];
export type RefundMethod = components['schemas']['RefundMethodDto'];
export type LotStock = components['schemas']['LotStockDto'];

/** Chia `num / den` làm tròn nửa ra xa số 0 — khớp `costing::round_div` ở backend (tính bằng BigInt). */
export function roundDiv(num: number | bigint, den: number | bigint): number {
  const n = BigInt(num);
  const d = BigInt(den);
  const negative = n < 0n !== d < 0n;
  const an = n < 0n ? -n : n;
  const ad = d < 0n ? -d : d;
  const q = (2n * an + ad) / (2n * ad);
  return Number(negative ? -q : q);
}

/** Thành tiền dòng: `round_div(qty_milli × đơn giá, 1000) − chiết khấu`. */
export function lineTotal(qtyMilli: number, unitPrice: number, discount: number): number {
  return roundDiv(BigInt(qtyMilli) * BigInt(unitPrice), 1000n) - discount;
}

/** Số lượng quy ra đơn vị cơ bản (phần nghìn); `null` khi không chia hết. */
export function baseQtyMilli(qtyMilli: number, factorMilli: number): number | null {
  const prod = BigInt(qtyMilli) * BigInt(factorMilli);
  return prod % 1000n === 0n ? Number(prod / 1000n) : null;
}

export function orderTotals(
  lines: { line_total?: number | null }[],
  discount: number,
  paid: number,
): { subtotal: number; total: number; debt: number } {
  const subtotal = lines.reduce((s, l) => s + (l.line_total ?? 0), 0);
  const total = subtotal - discount;
  return { subtotal, total, debt: total - paid };
}

/** Dòng hàng theo lô mà chưa có hạn dùng (chặn hoàn thành phiếu). */
export function missingExpiry(l: { track_lot: boolean; expiry_date?: string | null }): boolean {
  return l.track_lot && !l.expiry_date;
}

/** Hôm nay theo giờ máy, `YYYY-MM-DD`. */
export function todayLocal(d: Date = new Date()): string {
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  return `${d.getFullYear()}-${mm}-${dd}`;
}

/** `YYYY-MM-DD` → `dd/MM/yyyy` (không qua múi giờ). */
export function formatDay(ymd: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(ymd);
  return m ? `${m[3]}/${m[2]}/${m[1]}` : ymd;
}
