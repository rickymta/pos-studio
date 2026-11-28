// Máy chính giả cho test nhập hàng trên điện thoại: giữ phiếu `po1` trong bộ nhớ.
import type { Product } from '@/features/catalog/productModel';
import { COCA, COCA_HIT, unit } from '@/features/mobile/lookup/lookup.fixtures';
import type { Purchase, PurchaseLine } from '@/features/purchasing/purchaseModel';
import { json, stubApi } from '@/test/mobile';
import type { Call } from '@/test/mobile';

export { COCA };

/** Hàng không theo lô: lon (mã 8930000000011) và thùng 24 lon (mã 8930000000028, mặc định nhập). */
export const PEPSI: Product = {
  ...COCA,
  id: 'p3',
  sku: 'SP000003',
  name: 'Pepsi lon',
  base_unit: 'lon',
  track_lot: false,
  images: [],
  primary_image_id: null,
  units: [
    unit({
      id: 'u-lon',
      name: 'lon',
      factor_milli: 1000,
      is_default_sale: true,
      last_purchase_price: 7_000,
      barcodes: ['8930000000011'],
    }),
    unit({
      id: 'u-pthung',
      name: 'thùng',
      factor_milli: 24_000,
      is_default_purchase: true,
      last_purchase_price: 160_000,
      barcodes: ['8930000000028'],
      sort: 1,
    }),
  ],
};

const HITS: Record<string, { product: Product; unitId: string }> = {
  '8934588012345': { product: COCA, unitId: COCA_HIT.unit_id },
  '8930000000011': { product: PEPSI, unitId: 'u-lon' },
  '8930000000028': { product: PEPSI, unitId: 'u-pthung' },
};

export function line(over: Partial<PurchaseLine> = {}): PurchaseLine {
  return {
    id: 'l1',
    product_id: 'p3',
    product_name: 'Pepsi lon',
    sku: 'SP000003',
    track_lot: false,
    unit_id: 'u-pthung',
    unit_name: 'thùng',
    factor_milli: 24_000,
    qty_milli: 1000,
    unit_price: 160_000,
    discount: 0,
    line_total: 160_000,
    lot_no: null,
    expiry_date: null,
    ...over,
  };
}

export function order(lines: PurchaseLine[] = [], over: Partial<Purchase> = {}): Purchase {
  const subtotal = lines.reduce((s, l) => s + (l.line_total ?? 0), 0);
  return {
    id: 'po1',
    code: 'PN000001',
    status: 'draft',
    supplier_id: null,
    supplier_name: null,
    subtotal,
    discount: 0,
    total: subtotal,
    paid: 0,
    paid_method: 'cash',
    debt: subtotal,
    note: '',
    lines,
    created_by_name: 'Thủ kho',
    created_at: '2026-11-28T08:00:00.000Z',
    completed_at: null,
    ...over,
  };
}

export interface FakeServer {
  order: Purchase;
  calls: Call[];
  /** Thay cách trả lời `POST /purchases/po1/lines` (mặc định: thêm một dòng). */
  onAddLine?: (call: Call) => Response | Promise<Response>;
  onComplete?: () => Response;
}

/** `fetch` giả cho phiếu `po1`, hàng COCA / PEPSI, NCC `s1`. */
export function purchaseServer(initial: Purchase = order()): FakeServer {
  const srv: FakeServer = { order: initial, calls: [] };
  srv.calls = stubApi((c) => {
    const key = `${c.method} ${c.path}`;
    const code = /^GET \/api\/v1\/barcodes\/(.+)$/.exec(key)?.[1];
    if (code !== undefined) {
      const hit = HITS[decodeURIComponent(code)];
      if (!hit) return undefined; // 404
      const u = hit.product.units.find((x) => x.id === hit.unitId)!;
      return json(200, {
        product_id: hit.product.id,
        product_name: hit.product.name,
        unit_id: u.id,
        unit_name: u.name,
        factor_milli: u.factor_milli,
        sale_price: u.sale_price,
        primary_image_id: hit.product.primary_image_id ?? null,
      });
    }
    if (key === 'GET /api/v1/products/p1') return json(200, COCA);
    if (key === 'GET /api/v1/products/p3') return json(200, PEPSI);
    if (key === 'GET /api/v1/purchases/po1') return json(200, srv.order);
    if (key === 'GET /api/v1/purchases') {
      return json(200, {
        items: [
          {
            id: 'po1',
            code: 'PN000001',
            status: 'draft',
            supplier_name: null,
            line_count: srv.order.lines.length,
            total: srv.order.total,
            created_at: srv.order.created_at,
          },
        ],
        next_cursor: null,
      });
    }
    if (key === 'POST /api/v1/purchases') return json(201, srv.order);
    if (key === 'GET /api/v1/suppliers') {
      return json(200, { items: [{ id: 's1', name: 'NCC Một' }], next_cursor: null });
    }
    if (key === 'POST /api/v1/purchases/po1/lines') {
      if (srv.onAddLine) return srv.onAddLine(c);
      const b = c.body as { product_id: string; unit_id: string; qty_milli: number };
      srv.order = order([
        ...srv.order.lines,
        line({
          id: `l${srv.order.lines.length + 1}`,
          product_id: b.product_id,
          qty_milli: b.qty_milli,
        }),
      ]);
      return json(200, srv.order);
    }
    const lineId = /^(PATCH|DELETE) \/api\/v1\/purchases\/po1\/lines\/(.+)$/.exec(key)?.[2];
    if (lineId !== undefined) {
      const rest = srv.order.lines.filter((l) => l.id !== lineId);
      if (c.method === 'DELETE') srv.order = { ...srv.order, lines: rest };
      else {
        const patch = c.body as Partial<PurchaseLine>;
        const lines = srv.order.lines.map((l) => (l.id === lineId ? { ...l, ...patch } : l));
        srv.order = { ...srv.order, lines };
      }
      return json(200, srv.order);
    }
    if (key === 'PATCH /api/v1/purchases/po1') {
      srv.order = { ...srv.order, ...(c.body as Partial<Purchase>) };
      return json(200, srv.order);
    }
    if (key === 'POST /api/v1/purchases/po1/complete') {
      if (srv.onComplete) return srv.onComplete();
      srv.order = { ...srv.order, status: 'completed' };
      return json(200, srv.order);
    }
    return undefined;
  });
  return srv;
}

/** Quyền thủ kho dựng sẵn (có `product.view_cost`, không `purchase.edit_cost`). */
export const WAREHOUSE = ['product.view', 'product.view_cost', 'purchase.create'];
/** Chủ cửa hàng (rút gọn). */
export const OWNER = [
  'product.view',
  'product.view_cost',
  'purchase.create',
  'purchase.complete',
  'purchase.edit_cost',
];
