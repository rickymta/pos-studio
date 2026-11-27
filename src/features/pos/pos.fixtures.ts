import type { components } from '@/lib/api/schema';
import type { CartLine, PosTab } from './posModel';

type Hit = components['schemas']['SaleLookupDto'];

/** Dữ liệu mẫu cho test màn bán hàng. */
export function cartLine(over: Partial<CartLine> = {}): CartLine {
  return {
    key: 'k1',
    product_id: 'p1',
    sku: 'SP000001',
    name: 'Coca lon',
    base_unit: 'lon',
    unit_id: 'u1',
    unit_name: 'lon',
    factor_milli: 1000,
    units: [
      { unit_id: 'u1', name: 'lon', factor_milli: 1000, sale_price: 10000, is_default_sale: true },
      {
        unit_id: 'u2',
        name: 'thùng',
        factor_milli: 24000,
        sale_price: 220000,
        is_default_sale: false,
      },
    ],
    qty_milli: 1000,
    list_price: 10000,
    unit_price: 10000,
    track_lot: false,
    sellable_milli: 50000,
    ...over,
  };
}

export function tab(lines: CartLine[], over: Partial<PosTab> = {}): PosTab {
  return {
    id: '0190a000-0000-7000-8000-000000000001',
    no: 1,
    createdAt: '2026-11-28T08:00:00.000Z',
    lines,
    note: '',
    submit: 'idle',
    ...over,
  };
}

export function hitOf(over: Partial<Hit> = {}): Hit {
  const lon = {
    unit_id: 'u1',
    name: 'lon',
    factor_milli: 1000,
    sale_price: 10000,
    is_default_sale: true,
  };
  return {
    product_id: 'p1',
    sku: 'SP000001',
    name: 'Coca lon',
    base_unit: 'lon',
    is_weighed: false,
    track_lot: false,
    stock_qty_milli: 50000,
    sellable_qty_milli: 50000,
    expired_qty_milli: 0,
    primary_image_id: null,
    scale: null,
    unit: lon,
    units: [lon],
    ...over,
  };
}
