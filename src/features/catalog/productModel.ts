import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';
import { defaultUnits, newKey, normalizeBarcode } from './unitsModel';
import type { UnitDraft } from './unitsModel';

export type Product = components['schemas']['ProductDto'];
export type ProductRequest = components['schemas']['ProductRequest'];
export type ProductListItem = components['schemas']['ProductListItemDto'];
export type ProductPage = components['schemas']['ProductPage'];
export type Industry = components['schemas']['IndustryDto'];
export type Category = components['schemas']['CategoryDto'];
export type Supplier = components['schemas']['SupplierDto'];
export type SupplierPage = components['schemas']['SupplierPage'];
export type BarcodeHit = components['schemas']['BarcodeHitDto'];
export type ProductImage = components['schemas']['ProductImageDto'];

export interface ProductDraft {
  sku: string;
  name: string;
  category_id: string;
  brand: string;
  base_unit: string;
  track_lot: boolean;
  is_weighed: boolean;
  scale_plu: string;
  min_stock_milli: number;
  description: string;
  active: boolean;
  units: UnitDraft[];
}

/** Hàng mới; `barcode` (nếu có) điền sẵn vào đơn vị cơ bản. */
export function emptyDraft(barcode?: string): ProductDraft {
  const units = defaultUnits(vi.catalog.form.defaultBaseUnit);
  if (barcode) units[0]!.barcodes = [barcode];
  return {
    sku: '',
    name: '',
    category_id: '',
    brand: '',
    base_unit: vi.catalog.form.defaultBaseUnit,
    track_lot: false,
    is_weighed: false,
    scale_plu: '',
    min_stock_milli: 0,
    description: '',
    active: true,
    units,
  };
}

export function toDraft(p: Product): ProductDraft {
  return {
    sku: p.sku,
    name: p.name,
    category_id: p.category_id ?? '',
    brand: p.brand ?? '',
    base_unit: p.base_unit,
    track_lot: p.track_lot,
    is_weighed: p.is_weighed,
    scale_plu: p.scale_plu ?? '',
    min_stock_milli: p.min_stock_milli,
    description: p.description,
    active: p.active,
    units: p.units.map((u) => ({
      key: newKey(),
      id: u.id,
      name: u.name,
      factor_milli: u.factor_milli,
      sale_price: u.sale_price,
      last_purchase_price: u.last_purchase_price,
      for_sale: u.for_sale,
      for_purchase: u.for_purchase,
      is_default_sale: u.is_default_sale,
      is_default_purchase: u.is_default_purchase,
      barcodes: [...u.barcodes],
    })),
  };
}

/** R22: `last_purchase_price` chỉ gửi khi người dùng có `product.view_cost`. */
export function toRequest(d: ProductDraft, canViewCost: boolean): ProductRequest {
  const plu = d.scale_plu.trim();
  return {
    sku: d.sku.trim() || null,
    name: d.name.trim(),
    category_id: d.category_id || null,
    brand: d.brand.trim() || null,
    base_unit: d.base_unit.trim(),
    track_lot: d.track_lot,
    is_weighed: d.is_weighed,
    scale_plu: d.is_weighed ? plu : null,
    min_stock_milli: d.min_stock_milli,
    description: d.description.trim(),
    active: d.active,
    units: d.units.map((u) => ({
      id: u.id,
      name: u.name.trim(),
      factor_milli: u.factor_milli,
      sale_price: u.sale_price,
      ...(canViewCost && typeof u.last_purchase_price === 'number'
        ? { last_purchase_price: u.last_purchase_price }
        : {}),
      for_sale: u.for_sale,
      for_purchase: u.for_purchase,
      is_default_sale: u.is_default_sale,
      is_default_purchase: u.is_default_purchase,
      barcodes: u.barcodes.map((b) => normalizeBarcode(b)),
    })),
  };
}

/** Lỗi các trường ở thẻ "Thông tin", khoá theo tên trường của API. */
export function validateInfo(d: ProductDraft): Record<string, string> {
  const e = vi.catalog.form.errors;
  const errs: Record<string, string> = {};
  const name = d.name.trim();
  if (name === '' || [...name].length > 200) errs.name = e.name;
  const base = d.base_unit.trim();
  if (base === '' || [...base].length > 20) errs.base_unit = e.baseUnit;
  if (d.is_weighed && !/^\d{4,6}$/.test(d.scale_plu.trim())) errs.scale_plu = e.scalePlu;
  return errs;
}

/** Đổi đơn vị cơ bản thì đổi tên theo ở dòng đơn vị cơ bản (hệ số 1000). */
export function renameBaseUnit(units: UnitDraft[], name: string): UnitDraft[] {
  return units.map((u) => (u.factor_milli === 1000 ? { ...u, name } : u));
}

export function isDirty(a: ProductDraft, b: ProductDraft): boolean {
  const ignoreKey = (k: string, v: unknown) => (k === 'key' ? undefined : v);
  return JSON.stringify(a, ignoreKey) !== JSON.stringify(b, ignoreKey);
}
