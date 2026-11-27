import type { QueryClient } from '@tanstack/react-query';

/**
 * Query phụ thuộc tồn kho, giá nhập và công nợ NCC. Làm mới sau mọi chứng từ ghi kho / công nợ
 * (hoàn thành, huỷ phiếu nhập, trả NCC, cân bằng kiểm kho, nhập Excel): `staleTime` chung là
 * 30 giây nên không làm mới thì các màn khác vẫn hiện số cũ.
 */
const INVENTORY_KEYS = [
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
