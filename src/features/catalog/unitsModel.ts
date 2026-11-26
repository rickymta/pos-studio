import { formatQty } from '@/lib/format';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';

type ProductUnitInput = components['schemas']['ProductUnitRequest'];

export const MAX_PRICE = 1_000_000_000_000;

/** Cùng hình với `ProductUnitInput`, thêm `key` cục bộ để định danh dòng khi chưa có `id`. */
export type UnitDraft = Omit<ProductUnitInput, 'barcodes'> & {
  key: string;
  barcodes: string[];
};

export type UnitKind = 'sale' | 'purchase';

let counter = 0;
export function newKey(): string {
  counter += 1;
  return `k${counter}`;
}

/** Một đơn vị cơ bản, bật cả bán lẫn nhập, mặc định cả hai. */
export function defaultUnits(baseUnit: string): UnitDraft[] {
  return [
    {
      key: newKey(),
      name: baseUnit,
      factor_milli: 1000,
      sale_price: 0,
      for_sale: true,
      for_purchase: true,
      is_default_sale: true,
      is_default_purchase: true,
      barcodes: [],
    },
  ];
}

const flags = {
  sale: { use: 'for_sale', def: 'is_default_sale' },
  purchase: { use: 'for_purchase', def: 'is_default_purchase' },
} as const;

/** Đặt `key` làm mặc định bán/nhập, bỏ mặc định ở các đơn vị khác. */
export function setDefault(units: UnitDraft[], key: string, kind: UnitKind): UnitDraft[] {
  const def = flags[kind].def;
  return units.map((u) => ({ ...u, [def]: u.key === key }));
}

/**
 * Bật/tắt "dùng để bán/nhập". Tắt ở đơn vị đang là mặc định thì chuyển mặc định sang
 * đơn vị đầu tiên còn dùng được (không còn thì bỏ trống để `validateUnits` báo lỗi).
 */
export function setFor(
  units: UnitDraft[],
  key: string,
  kind: UnitKind,
  value: boolean,
): UnitDraft[] {
  const { use, def } = flags[kind];
  const next = units.map((u) => (u.key === key ? { ...u, [use]: value } : u));
  const target = next.find((u) => u.key === key);
  if (value || !target?.[def]) return next;
  const heir = next.find((u) => u.key !== key && u[use]);
  return next.map((u) => ({ ...u, [def]: heir ? u.key === heir.key : false }));
}

/** Xoá một đơn vị; nếu nó đang là mặc định thì chuyển mặc định sang đơn vị khác còn dùng được. */
export function removeUnit(units: UnitDraft[], key: string): UnitDraft[] {
  let next = units.filter((u) => u.key !== key);
  for (const kind of ['sale', 'purchase'] as const) {
    const { use, def } = flags[kind];
    if (next.some((u) => u[def])) continue;
    const heir = next.find((u) => u[use]);
    if (heir) next = setDefault(next, heir.key, kind);
  }
  return next;
}

/** `24000, "chai"` → `"= 24 chai"`. */
export function describeFactor(factorMilli: number, baseUnit: string): string {
  return `= ${formatQty(factorMilli, baseUnit)}`;
}

/** Giống `normalize_barcode` của backend: cắt khoảng trắng; đúng 12 chữ số (UPC-A) thì thêm số 0 đầu. */
export function normalizeBarcode(s: string): string {
  const t = s.trim();
  return /^\d{12}$/.test(t) ? `0${t}` : t;
}

// eslint-disable-next-line no-control-regex
const CONTROL_CHARS = /[\u0000-\u001f\u007f-\u009f]/;

/** Khoá lỗi: `units` (chung) hoặc `<key>.<trường>`; cùng quy tắc với backend (Task 6). */
export function validateUnits(units: UnitDraft[], baseUnit: string): Record<string, string> {
  const e = vi.catalog.units.errors;
  const errs: Record<string, string> = {};
  const general = (m: string) => {
    errs.units ??= m;
  };
  if (units.length === 0) {
    general(e.needOne);
    return errs;
  }

  const names = new Map<string, string>();
  const factors = new Set<number>();
  const codes = new Map<string, string>();
  for (const u of units) {
    const name = u.name.trim();
    if (name === '' || [...name].length > 20) errs[`${u.key}.name`] = e.name;
    else if (names.has(name.toLowerCase())) errs[`${u.key}.name`] = e.duplicateName;
    else names.set(name.toLowerCase(), u.key);

    if (!Number.isInteger(u.factor_milli) || u.factor_milli <= 0) {
      errs[`${u.key}.factor_milli`] = e.factor;
    } else if (factors.has(u.factor_milli)) {
      errs[`${u.key}.factor_milli`] = e.duplicateFactor;
    } else factors.add(u.factor_milli);

    if (!Number.isInteger(u.sale_price) || u.sale_price < 0 || u.sale_price > MAX_PRICE) {
      errs[`${u.key}.sale_price`] = e.price;
    }
    const cost = u.last_purchase_price;
    if (cost != null && (!Number.isInteger(cost) || cost < 0 || cost > MAX_PRICE)) {
      errs[`${u.key}.last_purchase_price`] = e.price;
    }

    for (const raw of u.barcodes) {
      const code = normalizeBarcode(raw);
      if (code === '' || [...code].length > 48 || CONTROL_CHARS.test(code)) {
        errs[`${u.key}.barcodes`] ??= e.barcodeFormat;
      } else if (codes.has(code)) {
        errs[`${u.key}.barcodes`] ??= e.duplicateBarcode(code);
      } else codes.set(code, u.key);
    }
  }

  const bases = units.filter((u) => u.factor_milli === 1000);
  if (bases.length !== 1) general(e.baseCount);
  else if (bases[0]!.name.trim() !== baseUnit.trim()) general(e.baseName);

  if (!units.some((u) => u.for_sale) || !units.some((u) => u.for_purchase)) {
    general(e.needSaleAndPurchase);
  }

  for (const kind of ['sale', 'purchase'] as const) {
    const { use, def } = flags[kind];
    const defaults = units.filter((u) => u[def]);
    const message = kind === 'sale' ? e.defaultSale : e.defaultPurchase;
    if (defaults.length === 0) general(message);
    for (const u of defaults) {
      if (defaults.length > 1 || !u[use]) errs[`${u.key}.${def}`] = message;
    }
  }
  return errs;
}
