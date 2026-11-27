// Dữ liệu mẫu cho test tra cứu / nhập hàng trên điện thoại.
import type { BarcodeHit, Product } from '@/features/catalog/productModel';
import type { LotStock } from '@/features/stock/stockModel';

type Unit = Product['units'][number];

export function unit(over: Partial<Unit> & Pick<Unit, 'id' | 'name' | 'factor_milli'>): Unit {
  return {
    barcodes: [],
    for_purchase: true,
    for_sale: true,
    is_default_purchase: false,
    is_default_sale: false,
    last_purchase_price: 8000,
    sale_price: 10000,
    sort: 0,
    ...over,
  };
}

export const COCA: Product = {
  id: 'p1',
  sku: 'SP000001',
  name: 'Coca-Cola',
  base_unit: 'chai',
  active: true,
  track_lot: true,
  is_weighed: false,
  description: '',
  min_stock_milli: 0,
  images: [{ id: 'img1', is_primary: true, sort: 0 }],
  primary_image_id: 'img1',
  updated_at: '2026-11-28T00:00:00Z',
  units: [
    unit({
      id: 'u-thung',
      name: 'thùng',
      factor_milli: 24_000,
      sale_price: 230_000,
      last_purchase_price: 180_000,
      is_default_purchase: true,
      barcodes: ['8934588012345'],
      sort: 0,
    }),
    unit({
      id: 'u-chai',
      name: 'chai',
      factor_milli: 1000,
      sale_price: 10_000,
      last_purchase_price: 7_500,
      is_default_sale: true,
      for_purchase: false,
      barcodes: ['8934588000014'],
      sort: 1,
    }),
  ],
};

export const COCA_HIT: BarcodeHit = {
  product_id: 'p1',
  product_name: 'Coca-Cola',
  unit_id: 'u-thung',
  unit_name: 'thùng',
  factor_milli: 24_000,
  sale_price: 230_000,
  primary_image_id: 'img1',
};

export const COCA_LOTS: LotStock[] = [
  {
    lot_id: 'lot1',
    lot_no: 'L01',
    expiry_date: '2026-12-05',
    days_left: 7,
    qty_milli: 200_000,
    status: 'expiring',
  },
  {
    lot_id: 'lot2',
    lot_no: null,
    expiry_date: '2027-06-01',
    days_left: 185,
    qty_milli: 34_000,
    status: 'ok',
  },
];

export const RICE: Product = {
  ...COCA,
  id: 'p2',
  sku: 'SP000002',
  name: 'Gạo ST25',
  base_unit: 'bao',
  active: false,
  track_lot: false,
  images: [],
  primary_image_id: null,
  units: [unit({ id: 'u-bao', name: 'bao', factor_milli: 1000, is_default_sale: true })],
};
