import type { ApiClient } from '@/lib/api/client';
import { ApiError } from '@/lib/api/errors';
import { createQueryClient } from '@/lib/api/hooks';
import { lookupCode, saleUnits, stockSummary } from './lookupModel';
import { COCA, COCA_HIT } from './lookup.fixtures';

interface Deferred {
  path: string;
  resolve: (v: unknown) => void;
  reject: (e: unknown) => void;
}

/** `api.get` giả: mỗi lời gọi chờ tới khi test trả lời. */
function deferredApi() {
  const pending: Deferred[] = [];
  const get = vi.fn(
    (path: string) =>
      new Promise((resolve, reject) => {
        pending.push({ path, resolve, reject });
      }),
  );
  const api = { get } as unknown as ApiClient;
  const take = async (path: string) => {
    await vi.waitFor(() => expect(pending.some((p) => p.path === path)).toBe(true));
    const i = pending.findIndex((p) => p.path === path);
    return pending.splice(i, 1)[0]!;
  };
  return { api, get, pending, take };
}

describe('lookupModel', () => {
  it('lookupCode: barcode → product + lots chạy song song (hai fetch bắt đầu trước khi cái nào xong)', async () => {
    const d = deferredApi();
    // Như ứng dụng: dữ liệu mới trong 30 s.
    const qc = createQueryClient();
    const out = lookupCode(d.api, '8934588012345', qc);
    (await d.take('/api/v1/barcodes/8934588012345')).resolve(COCA_HIT);
    // Cả hai request đã đi trước khi cái nào trả lời.
    await vi.waitFor(() => expect(d.pending.map((p) => p.path).sort()).toHaveLength(2));
    expect(d.pending.map((p) => p.path).sort()).toEqual([
      '/api/v1/products/p1',
      '/api/v1/stock/p1/lots',
    ]);
    (await d.take('/api/v1/stock/p1/lots')).resolve([]);
    (await d.take('/api/v1/products/p1')).resolve(COCA);
    expect(await out).toEqual({
      kind: 'found',
      code: '8934588012345',
      unitId: 'u-thung',
      product: COCA,
      lots: [],
    });
    // Đi qua cache với key dùng chung (màn tự làm mới theo sự kiện).
    expect(qc.getQueryData(['barcode', '8934588012345'])).toEqual(COCA_HIT);
    expect(qc.getQueryData(['product', 'p1'])).toEqual(COCA);
    expect(qc.getQueryData(['stock-lots', 'p1'])).toEqual([]);

    // Quét lại ngay: không hỏi lại máy chính.
    const again = lookupCode(d.api, '8934588012345', qc);
    await expect(again).resolves.toMatchObject({ kind: 'found' });
    expect(d.get).toHaveBeenCalledTimes(3);
  });

  it('lookupCode: 404 → not-found; 2xxxxxxxxxxxx 404 → scale-code', async () => {
    const notFound = new ApiError('NOT_FOUND', 'x', 404);
    const api = { get: vi.fn(() => Promise.reject(notFound)) } as unknown as ApiClient;
    expect(await lookupCode(api, '8930000000001')).toEqual({
      kind: 'not-found',
      code: '8930000000001',
    });
    expect(await lookupCode(api, '2000123004500')).toEqual({
      kind: 'scale-code',
      code: '2000123004500',
    });
    // Mã bắt đầu bằng 2 mà không đủ 13 số: không phải mã cân.
    expect((await lookupCode(api, '20001230')).kind).toBe('not-found');
    // Lỗi khác ném ra cho màn hình báo.
    const down = { get: vi.fn(() => Promise.reject(new ApiError('NETWORK_ERROR', 'x', 0))) };
    await expect(lookupCode(down as unknown as ApiClient, '1')).rejects.toMatchObject({
      code: 'NETWORK_ERROR',
    });
  });

  it('saleUnits: chỉ đơn vị bán, mặc định bán đứng đầu; stockSummary "9 thùng 18 chai"', () => {
    expect(saleUnits(COCA).map((u) => u.name)).toEqual(['chai', 'thùng']);
    expect(stockSummary([{ qty_milli: 200_000 }, { qty_milli: 34_000 }], COCA)).toBe(
      '9 thùng 18 chai',
    );
    expect(stockSummary([], COCA)).toBe('0 chai');
  });
});
