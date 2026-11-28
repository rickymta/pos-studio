import { act, fireEvent, screen, within } from '@testing-library/react';
import type * as Native from '@/lib/native';
import type * as RetryWrite from '@/lib/api/retryWrite';
import type { Product } from '@/features/catalog/productModel';
import { COCA, COCA_LOTS, unit } from '@/features/mobile/lookup/lookup.fixtures';
import { PEPSI } from '@/features/mobile/purchasing/purchase.fixtures';
import type { Stocktake, StocktakeLine } from '@/features/stocktake/stocktakeModel';
import { vi as t } from '@/locales/vi';
import { scanFeedback } from '@/lib/scanner/feedback';
import { useToasts } from '@/lib/toast';
import { useConnection } from '@/stores/connection';
import { useSession } from '@/stores/session';
import { fakeScanner as fake } from '@/test/fakeScanner';
import { clients, json, loginAs, renderMobile, stubApi } from '@/test/mobile';
import type { Call } from '@/test/mobile';

vi.mock(
  '@tauri-apps/plugin-barcode-scanner',
  async () => (await import('@/test/fakeScanner')).fakeScanner,
);
vi.mock('@/lib/scanner/feedback', () => ({ scanFeedback: vi.fn() }));
const camera = vi.hoisted(() => ({ on: false }));
vi.mock('@/lib/native', async (orig) => ({
  ...(await orig<typeof Native>()),
  canScanCamera: () => camera.on,
}));
// Gửi lại ngay, không chờ 1 s / 3 s.
vi.mock('@/lib/api/retryWrite', async (orig) => {
  const m = await orig<typeof RetryWrite>();
  return {
    ...m,
    sendWithRetry: <T,>(run: (id: string) => Promise<T>) =>
      m.sendWithRetry(run, { sleep: () => Promise.resolve() }),
  };
});

const s = t.mobile.stocktake;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

/** Hàng không theo lô thứ hai (mã 8930000000035). */
const BREAD: Product = {
  ...PEPSI,
  id: 'p4',
  sku: 'SP000004',
  name: 'Bánh mì',
  base_unit: 'cái',
  units: [
    unit({
      id: 'u-cai',
      name: 'cái',
      factor_milli: 1000,
      is_default_sale: true,
      is_default_purchase: true,
      barcodes: ['8930000000035'],
    }),
  ],
};

const PRODUCTS: Record<string, Product> = { p1: COCA, p3: PEPSI, p4: BREAD };
const HITS: Record<string, { product: Product; unitId: string }> = {
  '8934588012345': { product: COCA, unitId: 'u-thung' },
  '8930000000011': { product: PEPSI, unitId: 'u-lon' },
  '8930000000028': { product: PEPSI, unitId: 'u-pthung' },
  '8930000000035': { product: BREAD, unitId: 'u-cai' },
};

const STOCK: Record<string, number> = { p3: 30_000, p4: 5000 };

interface ScanBody {
  barcode?: string;
  product_id?: string;
  unit_id?: string | null;
  qty_milli?: number;
  lot_id?: string;
  lot_no?: string | null;
  expiry_date?: string;
  request_id?: string;
}

interface FakeServer {
  doc: Stocktake;
  calls: Call[];
  /** Đếm mù: bỏ tồn hệ thống / chênh lệch như máy chính với người thiếu `stocktake.balance`. */
  blind: boolean;
  /** Số lần trả lỗi mạng **sau khi** đã ghi (mất phản hồi). */
  dropResponses: number;
}

function stocktake(lines: StocktakeLine[] = [], over: Partial<Stocktake> = {}): Stocktake {
  return {
    id: 'st1',
    code: 'KK000001',
    status: 'counting',
    scope_note: 'Kệ nước ngọt',
    category_id: null,
    lines,
    created_by_name: 'Chủ',
    created_at: '2026-11-28T08:00:00.000Z',
    balanced_at: null,
    ...over,
  };
}

function view(srv: FakeServer): Stocktake {
  if (!srv.blind) return srv.doc;
  return {
    ...srv.doc,
    lines: srv.doc.lines.map((l) => {
      const rest = { ...l };
      delete rest.system_qty_milli;
      delete rest.diff_milli;
      return rest;
    }),
  };
}

/** Máy chính giả cho phiếu `st1`: cộng dồn theo `request_id` (gửi lại cùng id không cộng thêm). */
function stocktakeServer(initial: Stocktake = stocktake(), blind = true): FakeServer {
  const srv: FakeServer = { doc: initial, calls: [], blind, dropResponses: 0 };
  const applied = new Set<string>();

  function apply(b: ScanBody) {
    const hit = b.barcode ? HITS[b.barcode] : undefined;
    const product = hit?.product ?? PRODUCTS[b.product_id ?? '']!;
    const unitId = hit?.unitId ?? b.unit_id;
    const factor = product.units.find((u) => u.id === unitId)?.factor_milli ?? 1000;
    const add = ((b.qty_milli ?? 1000) * factor) / 1000;
    const same = (l: StocktakeLine) =>
      l.product_id === product.id &&
      (b.lot_id ? l.lot_id === b.lot_id : (l.expiry_date ?? null) === (b.expiry_date ?? null));
    const lines = [...srv.doc.lines];
    const i = lines.findIndex(same);
    const old = i >= 0 ? lines[i]! : undefined;
    const counted = (old?.counted_qty_milli ?? 0) + add;
    const system = old?.system_qty_milli ?? STOCK[product.id] ?? 0;
    const next: StocktakeLine = {
      id: old?.id ?? `l${lines.length + 1}`,
      product_id: product.id,
      name: product.name,
      sku: product.sku,
      base_unit: product.base_unit,
      track_lot: product.track_lot,
      lot_id: b.lot_id ?? null,
      lot_no: b.lot_no ?? (b.lot_id ? 'L01' : null),
      expiry_date: b.expiry_date ?? null,
      counted_qty_milli: counted,
      counted_at: '2026-11-28T09:00:00.000Z',
      system_qty_milli: system,
      diff_milli: counted - system,
    };
    if (i >= 0) lines[i] = next;
    else lines.push(next);
    srv.doc = { ...srv.doc, lines };
  }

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
    const pid = /^GET \/api\/v1\/products\/(p\d)$/.exec(key)?.[1];
    if (pid && PRODUCTS[pid]) return json(200, PRODUCTS[pid]);
    if (key === 'GET /api/v1/stock/p1/lots') return json(200, COCA_LOTS);
    if (key === 'GET /api/v1/stocktakes/st1') return json(200, view(srv));
    if (key === 'GET /api/v1/stocktakes') {
      return json(200, {
        items: [
          {
            id: 'st1',
            code: 'KK000001',
            status: 'counting',
            scope_note: srv.doc.scope_note,
            line_count: srv.doc.lines.length,
            counted_count: srv.doc.lines.filter((l) => l.counted_qty_milli != null).length,
            created_at: srv.doc.created_at,
            balanced_at: null,
          },
        ],
        next_cursor: null,
      });
    }
    if (key === 'POST /api/v1/stocktakes/st1/scans') {
      const b = c.body as ScanBody;
      if (!b.request_id || !applied.has(b.request_id)) {
        if (b.request_id) applied.add(b.request_id);
        apply(b);
      }
      if (srv.dropResponses > 0) {
        srv.dropResponses -= 1;
        return Promise.reject(new TypeError('Failed to fetch'));
      }
      return json(200, view(srv));
    }
    const lineId = /^(PATCH|DELETE) \/api\/v1\/stocktakes\/st1\/lines\/(.+)$/.exec(key)?.[2];
    if (lineId !== undefined) {
      const lines =
        c.method === 'DELETE'
          ? srv.doc.lines.filter((l) => l.id !== lineId)
          : srv.doc.lines.map((l) =>
              l.id === lineId ? { ...l, ...(c.body as Partial<StocktakeLine>) } : l,
            );
      srv.doc = { ...srv.doc, lines };
      return json(200, view(srv));
    }
    return undefined;
  });
  return srv;
}

const COUNTER = ['product.view', 'stocktake.count'];
const OWNER = ['product.view', 'stocktake.count', 'stocktake.balance'];

const scans = (srv: FakeServer) =>
  srv.calls.filter((c) => c.method === 'POST' && c.path === '/api/v1/stocktakes/st1/scans');
const gets = (srv: FakeServer) =>
  srv.calls.filter((c) => c.method === 'GET' && c.path === '/api/v1/stocktakes/st1').length;

function typeCode(code: string) {
  const input = screen.getByRole('textbox', { name: t.scanner.manualLabel });
  fireEvent.change(input, { target: { value: code } });
  fireEvent.click(screen.getByRole('button', { name: t.scanner.add }));
}

const overlay = () => document.querySelector<HTMLElement>('[data-scan-overlay]');

async function openCamera() {
  fireEvent.click(screen.getByRole('button', { name: t.scanner.camera }));
  await vi.waitFor(() => expect(fake.scanning).toBe(true));
}

/** Camera đọc một mã rồi chờ vòng quét quay lại (hoặc đóng). */
async function emit(code: string) {
  await act(async () => fake.emit(code));
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useConnection.getState().reset();
  useToasts.setState({ items: [] });
  vi.mocked(scanFeedback).mockClear();
  fake.reset();
  camera.on = false;
  window.history.replaceState({}, '', '/');
});
afterEach(() => vi.unstubAllGlobals());

describe('MobileStocktakePage', () => {
  it('danh sách phiếu đang kiểm: mã, ghi chú phạm vi, số dòng đã đếm; không tạo phiếu trên điện thoại', async () => {
    loginAs(COUNTER, 'thu_kho');
    const srv = stocktakeServer();
    const { router } = renderMobile('/stocktakes');
    const card = await screen.findByRole('link', { name: /KK000001/ });
    expect(card.textContent).toContain('Kệ nước ngọt');
    expect(card.textContent).toContain(s.progress(0, 0));
    const list = srv.calls.find((c) => c.path === '/api/v1/stocktakes');
    expect(list?.query.get('status')).toBe('counting');
    expect(screen.getByText(s.desktopOnly)).toBeTruthy();
    expect(screen.queryByRole('button', { name: t.stocktake.list.create })).toBeNull();
    fireEvent.click(card);
    await vi.waitFor(() => expect(router.state.location.pathname).toBe('/stocktakes/st1'));
  });

  it('quét liên tục: 3 mã không theo lô → 3 POST scans, mỗi cái một request_id khác nhau; mã trùng trong 1,5 s bị bỏ', async () => {
    camera.on = true;
    loginAs(COUNTER, 'thu_kho');
    const srv = stocktakeServer();
    renderMobile('/stocktakes/st1');
    await screen.findByText(s.noLines);
    await openCamera();

    await emit('8930000000011');
    await vi.waitFor(() => expect(scans(srv)).toHaveLength(1));
    await vi.waitFor(() => expect(fake.scanning).toBe(true));
    await emit('8930000000011'); // trùng trong 1,5 s: bỏ
    await vi.waitFor(() => expect(fake.scanning).toBe(true));
    await emit('8930000000028');
    await vi.waitFor(() => expect(scans(srv)).toHaveLength(2));
    await vi.waitFor(() => expect(fake.scanning).toBe(true));
    // Kết quả hiện trong lớp phủ camera: "+1 thùng", tổng theo đơn vị cơ bản.
    expect(within(overlay()!).getByRole('status').textContent).toBe(
      s.counted('Pepsi lon', '1 thùng', '25 lon'),
    );
    await emit('8930000000035');
    await vi.waitFor(() => expect(scans(srv)).toHaveLength(3));
    await vi.waitFor(() => expect(fake.scanning).toBe(true));

    const bodies = scans(srv).map((c) => c.body as ScanBody);
    expect(bodies.map((b) => b.barcode)).toEqual([
      '8930000000011',
      '8930000000028',
      '8930000000035',
    ]);
    expect(bodies.every((b) => b.qty_milli === 1000 && UUID.test(b.request_id ?? ''))).toBe(true);
    expect(new Set(bodies.map((b) => b.request_id)).size).toBe(3);
    // Camera vẫn mở (quét liên tục).
    expect(overlay()).not.toBeNull();

    fireEvent.click(screen.getByRole('button', { name: t.scanner.cancel }));
    expect(overlay()).toBeNull();
    // Số đếm trên danh sách: 25 lon, 1 cái; đếm mù nên không có tồn hệ thống.
    const pepsi = await screen.findByRole('button', { name: /Pepsi lon/ });
    expect(pepsi.textContent).toContain('25 lon');
    expect(pepsi.textContent).not.toContain('Tồn hệ thống');
    expect(screen.getByRole('button', { name: /Bánh mì/ }).textContent).toContain('1 cái');
    expect(screen.getByRole('status').textContent).toBe(s.counted('Bánh mì', '1 cái', '1 cái'));
  });

  it('hàng theo lô: camera dừng, LotDialog hiện; chọn lô → POST scans có lot_id rồi quét tiếp', async () => {
    camera.on = true;
    loginAs(COUNTER, 'thu_kho');
    const srv = stocktakeServer();
    renderMobile('/stocktakes/st1');
    await screen.findByText(s.noLines);
    await openCamera();

    await emit('8934588012345');
    const dialog = await screen.findByRole('dialog', {
      name: t.stocktake.form.lotDialog.title('Coca-Cola'),
    });
    expect(overlay()).toBeNull();
    expect(fake.scanning).toBe(false);
    expect(document.documentElement.classList.contains('scanning')).toBe(false);
    expect(scans(srv)).toHaveLength(0);

    // Đếm mù (thủ kho, thiếu stocktake.balance): hộp chọn lô không lộ tồn từng lô.
    fireEvent.click(await within(dialog).findByRole('radio', { name: /L01/ }));
    expect(dialog.querySelector('[data-lot-qty]')).toBeNull();
    expect(dialog.textContent).not.toContain('200');
    fireEvent.click(
      within(dialog).getByRole('button', { name: t.stocktake.form.lotDialog.confirm }),
    );
    await vi.waitFor(() => expect(scans(srv)).toHaveLength(1));
    expect(scans(srv)[0]!.body).toEqual({
      barcode: '8934588012345',
      qty_milli: 1000,
      lot_id: 'lot1',
      request_id: expect.stringMatching(UUID),
    });
    // Quét tiếp: camera mở lại; mã vừa đếm còn trước camera không bị tính lại ngay.
    await vi.waitFor(() => expect(fake.scanning).toBe(true));
    expect(overlay()).not.toBeNull();
    expect(within(overlay()!).getByRole('status').textContent).toBe(
      s.counted('Coca-Cola', '1 thùng', '24 chai'),
    );
    await emit('8934588012345');
    await vi.waitFor(() => expect(fake.scanning).toBe(true));
    expect(screen.queryByRole('dialog', { name: /Chọn lô/ })).toBeNull();
    expect(scans(srv)).toHaveLength(1);
  });

  it('NETWORK_ERROR một lần → gửi lại cùng request_id, số đếm chỉ tăng một lần (server giả kiểm id)', async () => {
    loginAs(COUNTER, 'thu_kho');
    const srv = stocktakeServer();
    srv.dropResponses = 1;
    renderMobile('/stocktakes/st1');
    await screen.findByText(s.noLines);
    typeCode('8930000000011');
    expect(await screen.findByText(s.counted('Pepsi lon', '1 lon', '1 lon'))).toBeTruthy();
    const posts = scans(srv);
    expect(posts).toHaveLength(2);
    const ids = posts.map((c) => (c.body as ScanBody).request_id);
    expect(ids[0]).toMatch(UUID);
    expect(ids[1]).toBe(ids[0]);
    expect(srv.doc.lines[0]!.counted_qty_milli).toBe(1000);
    expect(scanFeedback).toHaveBeenCalledWith('ok');
  });

  it('WRITE_UNCERTAIN → dừng quét, thông báo, tải lại phiếu', async () => {
    camera.on = true;
    loginAs(COUNTER, 'thu_kho');
    const srv = stocktakeServer();
    srv.dropResponses = 99;
    renderMobile('/stocktakes/st1');
    await screen.findByText(s.noLines);
    const before = gets(srv);
    await openCamera();
    await emit('8930000000011');
    expect(await screen.findByText(s.uncertain('8930000000011'))).toBeTruthy();
    expect(scans(srv)).toHaveLength(3);
    expect(new Set(scans(srv).map((c) => (c.body as ScanBody).request_id)).size).toBe(1);
    expect(overlay()).toBeNull();
    expect(fake.scanning).toBe(false);
    await vi.waitFor(() => expect(gets(srv)).toBeGreaterThan(before));
    // Phiếu tải lại cho thấy lần quét thật ra đã được tính (một lần).
    expect((await screen.findByRole('button', { name: /Pepsi lon/ })).textContent).toContain(
      '1 lon',
    );
    expect(scanFeedback).toHaveBeenCalledWith('error');
  });

  it('mã lạ → báo lỗi, không gửi; số lượng mỗi lần quét theo đơn vị của mã', async () => {
    loginAs(COUNTER, 'thu_kho');
    const srv = stocktakeServer();
    renderMobile('/stocktakes/st1');
    await screen.findByText(s.noLines);
    typeCode('1111111111116');
    expect((await screen.findByRole('alert')).textContent).toBe(s.notFound('1111111111116'));
    expect(scanFeedback).toHaveBeenCalledWith('error');
    expect(scans(srv)).toHaveLength(0);

    fireEvent.click(screen.getByRole('button', { name: t.mobile.qty.inc }));
    typeCode('8930000000028');
    expect(await screen.findByText(s.counted('Pepsi lon', '2 thùng', '48 lon'))).toBeTruthy();
    expect((scans(srv)[0]!.body as ScanBody).qty_milli).toBe(2000);
  });

  it('sửa số đếm tuyệt đối → PATCH counted_qty_milli; xoá dòng → DELETE', async () => {
    loginAs(COUNTER, 'thu_kho');
    const srv = stocktakeServer();
    renderMobile('/stocktakes/st1');
    await screen.findByText(s.noLines);
    typeCode('8930000000028');
    fireEvent.click(await screen.findByRole('button', { name: /Pepsi lon/ }));
    let sheet = await screen.findByRole('dialog', { name: s.editTitle });
    const input = within(sheet).getByLabelText(s.countLabel) as HTMLInputElement;
    expect(input.value).toBe('24');
    fireEvent.change(input, { target: { value: '20' } });
    fireEvent.click(within(sheet).getByRole('button', { name: s.save }));
    expect(await screen.findByText(s.saved)).toBeTruthy();
    expect(srv.calls.find((c) => c.method === 'PATCH')).toMatchObject({
      path: '/api/v1/stocktakes/st1/lines/l1',
      body: { counted_qty_milli: 20_000 },
    });
    expect(screen.getByRole('button', { name: /Pepsi lon/ }).textContent).toContain('20 lon');

    fireEvent.click(screen.getByRole('button', { name: /Pepsi lon/ }));
    sheet = await screen.findByRole('dialog', { name: s.editTitle });
    fireEvent.click(within(sheet).getByRole('button', { name: s.removeLine }));
    const confirm = await screen.findByRole('alertdialog', { name: s.removeTitle('Pepsi lon') });
    fireEvent.click(within(confirm).getByRole('button', { name: s.removeLine }));
    expect(await screen.findByText(s.noLines)).toBeTruthy();
    expect(srv.calls.find((c) => c.method === 'DELETE')?.path).toBe(
      '/api/v1/stocktakes/st1/lines/l1',
    );
  });

  it('không có nút Cân bằng / Huỷ phiếu trên điện thoại', async () => {
    // Kể cả chủ (có stocktake.balance): thấy tồn hệ thống / lệch nhưng không cân bằng được.
    loginAs(OWNER, 'chu');
    stocktakeServer(stocktake(), false);
    renderMobile('/stocktakes/st1');
    await screen.findByText(s.noLines);
    typeCode('8930000000011');
    const line = await screen.findByRole('button', { name: /Pepsi lon/ });
    expect(line.textContent).toContain(s.system('30 lon'));
    expect(line.textContent).toContain(s.diff('-29 lon'));
    expect(screen.getByRole('button', { name: t.stocktake.form.filter.diff })).toBeTruthy();
    expect(screen.queryByRole('button', { name: t.stocktake.form.balance })).toBeNull();
    expect(screen.queryByRole('button', { name: t.stocktake.form.cancel })).toBeNull();
  });

  it('đếm mù: thủ kho không thấy tồn hệ thống và không có lọc "Lệch"', async () => {
    loginAs(COUNTER, 'thu_kho');
    stocktakeServer();
    renderMobile('/stocktakes/st1');
    await screen.findByText(s.noLines);
    typeCode('8930000000011');
    const line = await screen.findByRole('button', { name: /Pepsi lon/ });
    expect(line.textContent).not.toContain(s.system('30 lon'));
    expect(screen.queryByRole('button', { name: t.stocktake.form.filter.diff })).toBeNull();
  });

  it('stocktake.changed sang balanced → dừng quét, chỉ đọc', async () => {
    camera.on = true;
    loginAs(COUNTER, 'thu_kho');
    const srv = stocktakeServer();
    renderMobile('/stocktakes/st1');
    await screen.findByText(s.noLines);
    typeCode('8930000000011');
    await screen.findByRole('button', { name: /Pepsi lon/ });
    await openCamera();

    // Máy chính cân bằng phiếu; sự kiện `stocktake.changed` làm mới key `stocktake`.
    srv.doc = { ...srv.doc, status: 'balanced' };
    await act(() => clients.qc!.invalidateQueries({ queryKey: ['stocktake'] }));
    expect(
      await screen.findByText(t.stocktake.form.readOnlyBalanced, { selector: '[role=status]' }),
    ).toBeTruthy();
    expect(overlay()).toBeNull();
    expect(fake.cancel).toHaveBeenCalled();
    expect(fake.scanning).toBe(false);
    expect(screen.queryByRole('textbox', { name: t.scanner.manualLabel })).toBeNull();
    expect(screen.queryByRole('combobox')).toBeNull();
    // Dòng không bấm để sửa được nữa.
    expect(screen.queryByRole('button', { name: /Pepsi lon/ })).toBeNull();
  });
});
