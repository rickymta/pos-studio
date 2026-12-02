import type { Query, QueryClient } from '@tanstack/react-query';
import { PASSIVE_KEYS } from './eventMap';

/**
 * Làm mới một query key; key trong `PASSIVE_KEYS` (báo cáo) chỉ bị đánh dấu cũ, không tải lại
 * ngay (T13).
 */
export function invalidateKey(qc: QueryClient, key: string): void {
  if (PASSIVE_KEYS.includes(key)) {
    void qc.invalidateQueries({ queryKey: [key], refetchType: 'none' });
  } else {
    void qc.invalidateQueries({ queryKey: [key] });
  }
}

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
  'overview',
  'report',
];

export function invalidateInventory(qc: QueryClient): void {
  for (const k of INVENTORY_KEYS) invalidateKey(qc, k);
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
  'overview',
  'report',
];

/** Làm mới sau thanh toán, trả hàng, huỷ hoá đơn / phiếu trả, thu nợ khách (kèm tồn kho). */
export function invalidateSales(qc: QueryClient): void {
  for (const k of SALES_KEYS) invalidateKey(qc, k);
  invalidateInventory(qc);
}

const isPassive = (q: Query) => PASSIVE_KEYS.includes(String(q.queryKey[0]));

/**
 * Làm mới mọi query: kết nối lại sau khi mất (không phát lại sự kiện đã lỡ, N9), `resync`. Key
 * bị động (báo cáo) vẫn chỉ bị đánh dấu cũ như `invalidateKey` (T13): nối lại khi đang mở báo
 * cáo năm không tự chạy lại truy vấn nặng, trang hiện "Có số liệu mới — Làm mới".
 */
export function invalidateAll(qc: QueryClient): void {
  void qc.invalidateQueries({ predicate: (q) => !isPassive(q) });
  void qc.invalidateQueries({ predicate: isPassive, refetchType: 'none' });
}
