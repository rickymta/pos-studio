import { MAX_PRICE } from '@/features/catalog/unitsModel';
import type { Product } from '@/features/catalog/productModel';
import { baseQtyMilli } from '@/features/purchasing/purchaseModel';
import { vi } from '@/locales/vi';

type Unit = Product['units'][number];

/** Thẻ hàng đang soạn trên điện thoại (một lần quét / chọn hàng). */
export interface LineDraft {
  unitId: string;
  qtyMilli: number;
  /** Giá người dùng gõ; `null` = chưa sửa (máy chính dùng giá nhập gần nhất, không gửi). */
  price: number | null;
  lotNo: string;
  /** `YYYY-MM-DD` hoặc rỗng. */
  expiry: string;
}

/** Ô giá nhập trên thẻ hàng (RF3): ẩn / chỉ đọc giá nhập gần nhất / sửa được. */
export type PriceMode = 'hidden' | 'readonly' | 'edit';

export function priceMode(perms: readonly string[]): PriceMode {
  if (!perms.includes('product.view_cost')) return 'hidden';
  return perms.includes('purchase.edit_cost') ? 'edit' : 'readonly';
}

/** Các đơn vị nhập được; hàng không khai đơn vị nhập nào thì mọi đơn vị. */
export function purchaseUnits(product: Pick<Product, 'units'>): Unit[] {
  const units = product.units.filter((u) => u.for_purchase);
  return units.length > 0 ? units : product.units;
}

/**
 * Đơn vị mặc định của thẻ hàng (spec 7.2): đơn vị của mã vừa quét nếu đơn vị đó dùng để nhập,
 * không thì đơn vị nhập mặc định (rồi tới đơn vị nhập đầu tiên).
 */
export function defaultPurchaseUnit(
  product: Pick<Product, 'units'>,
  scannedUnitId?: string,
): Unit | undefined {
  const units = purchaseUnits(product);
  return (
    units.find((u) => u.id === scannedUnitId) ??
    units.find((u) => u.is_default_purchase) ??
    units[0]
  );
}

/** Lỗi đầu tiên của thẻ hàng (chặn nút "Thêm vào phiếu"), `null` khi hợp lệ. */
export function lineDraftValid(
  draft: LineDraft,
  product: Pick<Product, 'units' | 'track_lot'>,
): string | null {
  const unit = product.units.find((u) => u.id === draft.unitId);
  if (!unit) return vi.mobile.purchase.pickUnit;
  if (draft.qtyMilli <= 0) return vi.purchasing.form.errors.qtyPositive;
  if (baseQtyMilli(draft.qtyMilli, unit.factor_milli) === null) {
    return vi.purchasing.form.errors.qtyNotDivisible;
  }
  if (draft.price !== null && (draft.price < 0 || draft.price > MAX_PRICE)) {
    return vi.mobile.purchase.priceInvalid;
  }
  // A14: hàng theo lô phải có hạn dùng ngay lúc thêm (người cầm hộp mới thấy HSD).
  if (product.track_lot && !draft.expiry) return vi.mobile.purchase.needExpiry;
  return null;
}
