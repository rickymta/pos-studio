import type { QueryClient } from '@tanstack/react-query';

/**
 * Query phụ thuộc tồn kho, giá nhập và công nợ NCC. Làm mới sau mọi chứng từ ghi kho / công nợ
 * (hoàn thành, huỷ phiếu nhập, trả NCC, cân bằng kiểm kho, nhập Excel): `staleTime` chung là
 * 30 giây nên không làm mới thì các màn khác vẫn hiện số cũ.
 */
export const INVENTORY_KEYS = [
  'products',
  'product',
  'product-picker',
  'barcode',
  'suppliers',
  'supplier-debt',
  'stock',
  'stock-lots',
  'stock-ledger',
  'purchases',
  'purchase',
  'purchase-returns',
  'purchase-return',
];

export function invalidateInventory(qc: QueryClient): void {
  for (const k of INVENTORY_KEYS) void qc.invalidateQueries({ queryKey: [k] });
}

/** Query phụ thuộc bán hàng: hoá đơn, trả hàng, khách và công nợ khách, ca, sổ quỹ. */
export const SALES_KEYS = [
  'invoices',
  'invoice',
  'sale-returns',
  'sale-return',
  'customers',
  'customer',
  'customer-debt',
  'shift-current',
  'shifts',
  'shift',
  'cash-book',
];

/** Làm mới sau thanh toán, trả hàng, huỷ hoá đơn / phiếu trả, thu nợ khách (kèm tồn kho). */
export function invalidateSales(qc: QueryClient): void {
  for (const k of SALES_KEYS) void qc.invalidateQueries({ queryKey: [k] });
  invalidateInventory(qc);
}

/** Làm mới mọi query: kết nối lại sau khi mất (không phát lại sự kiện đã lỡ, N9), `resync`. */
export function invalidateAll(qc: QueryClient): void {
  void qc.invalidateQueries();
}
