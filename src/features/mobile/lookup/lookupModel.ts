import type { QueryClient } from '@tanstack/react-query';
import type { BarcodeHit, Product } from '@/features/catalog/productModel';
import type { LotStock } from '@/features/stock/stockModel';
import { unitsOf } from '@/features/stock/stockModel';
import { ApiError } from '@/lib/api/errors';
import type { ApiClient } from '@/lib/api/client';
import { formatStockQty } from '@/lib/format';
import type { QtyUnit } from '@/lib/format';

export type ProductUnit = Product['units'][number];

/** Kết quả tra một mã vạch trên điện thoại (A12). */
export type LookupResult =
  | {
      kind: 'found';
      code: string;
      /** Đơn vị gắn với mã vừa quét. */
      unitId: string;
      product: Product;
      lots: LotStock[];
    }
  | { kind: 'not-found'; code: string }
  /** Mã cân (bắt đầu bằng `2`, 13 số) không có trong bảng mã vạch: tra theo tên hàng. */
  | { kind: 'scale-code'; code: string };

/** Thời gian giữ kết quả tra mã vạch (một mã quét đi quét lại không gọi lại máy chính). */
export const BARCODE_STALE_MS = 60_000;

const SCALE_CODE_RE = /^2\d{12}$/;

/** `GET /barcodes/{code}` (cache 60 s, key `['barcode', code]` khi có `qc`). */
export function fetchBarcode(api: ApiClient, code: string, qc?: QueryClient): Promise<BarcodeHit> {
  const run = () => api.get<BarcodeHit>(`/api/v1/barcodes/${encodeURIComponent(code)}`);
  if (!qc) return run();
  return qc.fetchQuery({ queryKey: ['barcode', code], queryFn: run, staleTime: BARCODE_STALE_MS });
}

/**
 * Hàng và tồn theo lô, gọi **song song** (`GET /products/{id}` + `GET /stock/{id}/lots`). Có `qc`
 * thì đi qua cache với key của desktop (`['product', id]`, `['stock-lots', id]`), để màn tra cứu
 * tự làm mới theo `product.changed` / `stock.changed`.
 */
export function fetchProductAndLots(
  api: ApiClient,
  productId: string,
  qc?: QueryClient,
): Promise<[Product, LotStock[]]> {
  const product = () => api.get<Product>(`/api/v1/products/${productId}`);
  const lots = () => api.get<LotStock[]>(`/api/v1/stock/${productId}/lots`);
  if (!qc) return Promise.all([product(), lots()]);
  return Promise.all([
    qc.fetchQuery({ queryKey: ['product', productId], queryFn: product }),
    qc.fetchQuery({ queryKey: ['stock-lots', productId], queryFn: lots }),
  ]);
}

/** Tra một mã vạch: mã → hàng + lô (2 vòng mạng). 404 → `not-found` / `scale-code`. */
export async function lookupCode(
  api: ApiClient,
  code: string,
  qc?: QueryClient,
): Promise<LookupResult> {
  let hit: BarcodeHit;
  try {
    hit = await fetchBarcode(api, code, qc);
  } catch (e) {
    if (e instanceof ApiError && e.code === 'NOT_FOUND') {
      return { kind: SCALE_CODE_RE.test(code) ? 'scale-code' : 'not-found', code };
    }
    throw e;
  }
  const [product, lots] = await fetchProductAndLots(api, hit.product_id, qc);
  return { kind: 'found', code, unitId: hit.unit_id, product, lots };
}

/** Đơn vị bán, đơn vị bán mặc định đứng đầu, còn lại theo thứ tự của hàng. */
export function saleUnits(product: Pick<Product, 'units'>): ProductUnit[] {
  return product.units
    .filter((u) => u.for_sale)
    .sort((a, b) => Number(b.is_default_sale) - Number(a.is_default_sale) || a.sort - b.sort);
}

/** Đơn vị hiển thị tồn của hàng (bán hoặc nhập được, luôn có đơn vị cơ bản), như `StockRow`. */
export function displayUnits(product: Pick<Product, 'base_unit' | 'units'>): QtyUnit[] {
  const display = product.units
    .filter((u) => u.for_sale || u.for_purchase)
    .map((u) => ({ name: u.name, factor_milli: u.factor_milli }));
  return unitsOf({ base_unit: product.base_unit, display_units: display });
}

/** Tổng tồn của các lô theo đơn vị lớn kèm lẻ ("9 thùng 18 chai"), như trang Tồn kho. */
export function stockSummary(
  lots: readonly Pick<LotStock, 'qty_milli'>[],
  product: Pick<Product, 'base_unit' | 'units'>,
): string {
  const total = lots.reduce((s, l) => s + l.qty_milli, 0);
  return formatStockQty(total, displayUnits(product));
}
