import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { StocktakePage } from './StocktakePage';

const f = t.stocktake.form;

type Line = Record<string, unknown>;

const coca: Line = {
  id: 'l1',
  product_id: 'p1',
  sku: 'SP000001',
  name: 'Coca lon',
  base_unit: 'lon',
  track_lot: false,
  lot_id: null,
  lot_no: null,
  expiry_date: null,
  counted_qty_milli: 3000,
  counted_at: '2026-11-26T08:10:00.000Z',
  system_qty_milli: 5000,
  diff_milli: -2000,
};

const milk: Line = {
  id: 'l2',
  product_id: 'p2',
  sku: 'SP000002',
  name: 'Sữa tươi',
  base_unit: 'hộp',
  track_lot: true,
  lot_id: 'lot1',
  lot_no: 'L01',
  expiry_date: '2027-01-31',
  counted_qty_milli: 4000,
  counted_at: '2026-11-26T08:12:00.000Z',
  system_qty_milli: 4000,
  diff_milli: 0,
};

const bread: Line = {
  id: 'l3',
  product_id: 'p3',
  sku: 'SP000003',
  name: 'Bánh mì',
  base_unit: 'cái',
  track_lot: false,
  lot_id: null,
  lot_no: null,
  expiry_date: null,
  counted_qty_milli: null,
  counted_at: null,
  system_qty_milli: 7000,
  diff_milli: null,
};

/** Đếm mù: máy chính bỏ hẳn tồn hệ thống và chênh lệch. */
function blind(l: Line): Line {
  const rest = { ...l };
  delete rest.system_qty_milli;
  delete rest.diff_milli;
  return rest;
}

function stocktake(lines: Line[], extra: Record<string, unknown> = {}) {
  return {
    id: 'st1',
    code: 'KK000001',
    status: 'counting',
    scope_note: '',
    category_id: null,
    lines,
    created_by_name: 'Chủ',
    created_at: '2026-11-26T08:00:00.000Z',
    balanced_at: null,
    ...extra,
  };
}

const products: Record<string, unknown> = {
  p1: {
    id: 'p1',
    sku: 'SP000001',
    name: 'Coca lon',
    base_unit: 'lon',
    track_lot: false,
    units: [],
  },
  p2: { id: 'p2', sku: 'SP000002', name: 'Sữa tươi', base_unit: 'hộp', track_lot: true, units: [] },
};

const barcodes: Record<string, unknown> = {
  '8935049500469': { product_id: 'p1', unit_id: 'u1', product_name: 'Coca lon' },
  '8934673000017': { product_id: 'p2', unit_id: 'u3', product_name: 'Sữa tươi' },
};

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

interface Call {
  method: string;
  path: string;
  body?: unknown;
}

function fakeApi(
  initial: ReturnType<typeof stocktake>,
  handlers: Record<string, () => unknown> = {},
) {
  const calls: Call[] = [];
  let current = initial;
  const fn = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
    calls.push({ method, path: url.pathname, body });
    const h = handlers[`${method} ${url.pathname}`];
    if (h) {
      const out = h();
      if (out instanceof Response) return Promise.resolve(out);
      current = out as typeof current;
      return Promise.resolve(json(200, out));
    }
    if (method === 'GET' && url.pathname === '/api/v1/stocktakes/st1')
      return Promise.resolve(json(200, current));
    const b = /^\/api\/v1\/barcodes\/(\d+)$/.exec(url.pathname);
    if (b && barcodes[b[1]!]) return Promise.resolve(json(200, barcodes[b[1]!]));
    const p = /^\/api\/v1\/products\/(\w+)$/.exec(url.pathname);
    if (p && products[p[1]!]) return Promise.resolve(json(200, products[p[1]!]));
    if (url.pathname === '/api/v1/stock/p2/lots')
      return Promise.resolve(
        json(200, [
          {
            lot_id: 'lot1',
            lot_no: 'L01',
            expiry_date: '2027-01-31',
            qty_milli: 4000,
            status: 'ok',
          },
          {
            lot_id: 'lot2',
            lot_no: 'L02',
            expiry_date: '2027-03-31',
            qty_milli: 2000,
            status: 'ok',
          },
        ]),
      );
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', fn);
  return calls;
}

function renderPage(permissions: string[]) {
  useSession.setState({ permissions });
  const router = createMemoryRouter([{ path: '/stocktakes/:id', element: <StocktakePage /> }], {
    initialEntries: ['/stocktakes/st1'],
  });
  return render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

function scan(code: string) {
  for (const key of [...code, 'Enter']) {
    window.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
  }
}

const COUNTER = ['stocktake.count', 'product.view'];
const MANAGER = ['stocktake.count', 'stocktake.balance', 'product.view'];
const rowOf = (name: string) => screen.getByText(name).closest('tr')!;
const scans = (calls: Call[]) => calls.filter((c) => c.path === '/api/v1/stocktakes/st1/scans');

afterEach(() => vi.unstubAllGlobals());

describe('StocktakePage', () => {
  it('quét 3 lần gọi /scans 3 lần; không có cột Tồn hệ thống khi thiếu stocktake.balance', async () => {
    let n = 0;
    const calls = fakeApi(stocktake([]), {
      'POST /api/v1/stocktakes/st1/scans': () =>
        stocktake([blind({ ...coca, counted_qty_milli: ++n * 1000 })]),
    });
    renderPage(COUNTER);
    await screen.findByText(f.noLines);
    scan('8935049500469');
    await waitFor(() => expect(scans(calls)).toHaveLength(1));
    scan('8935049500469');
    scan('8935049500469');
    await waitFor(() => expect(scans(calls)).toHaveLength(3));
    expect(scans(calls).map((c) => c.body)).toEqual(
      Array(3).fill({ barcode: '8935049500469', qty_milli: 1000 }),
    );
    await waitFor(() =>
      expect((within(rowOf('Coca lon')).getByLabelText(f.counted) as HTMLInputElement).value).toBe(
        '3',
      ),
    );
    expect(screen.getByRole('columnheader', { name: f.counted })).toBeTruthy();
    expect(screen.queryByRole('columnheader', { name: f.system })).toBeNull();
    expect(screen.queryByRole('columnheader', { name: f.diff })).toBeNull();
    expect(screen.queryByRole('button', { name: f.filter.diff })).toBeNull();
    expect(screen.queryByRole('button', { name: f.balance })).toBeNull();
  });

  it('số lượng mỗi lần quét áp dụng cho lần quét (vd. theo thùng)', async () => {
    const calls = fakeApi(stocktake([]), {
      'POST /api/v1/stocktakes/st1/scans': () => stocktake([blind(coca)]),
    });
    renderPage(COUNTER);
    await screen.findByText(f.noLines);
    const user = userEvent.setup();
    const per = screen.getByLabelText(f.perScan);
    await user.clear(per);
    await user.type(per, '6');
    await user.click(document.body);
    // Cách lần gõ tay đủ lâu để bộ nghe máy quét không ghép phím "6" vào mã.
    await new Promise((r) => setTimeout(r, 60));
    scan('8935049500469');
    await waitFor(() =>
      expect(scans(calls).map((c) => c.body)).toEqual([
        { barcode: '8935049500469', qty_milli: 6000 },
      ]),
    );
  });

  it('hàng theo lô hỏi lô: chọn lô có sẵn hoặc nhập hạn dùng mới', async () => {
    const calls = fakeApi(stocktake([]), {
      'POST /api/v1/stocktakes/st1/scans': () => stocktake([blind(milk)]),
    });
    renderPage(COUNTER);
    await screen.findByText(f.noLines);
    const user = userEvent.setup();

    scan('8934673000017');
    let dialog = await screen.findByRole('dialog', { name: f.lotDialog.title('Sữa tươi') });
    await user.click(await within(dialog).findByRole('radio', { name: /L02/ }));
    await user.click(within(dialog).getByRole('button', { name: f.lotDialog.confirm }));
    await waitFor(() =>
      expect(scans(calls).map((c) => c.body)).toEqual([
        { barcode: '8934673000017', qty_milli: 1000, lot_id: 'lot2' },
      ]),
    );

    scan('8934673000017');
    dialog = await screen.findByRole('dialog', { name: f.lotDialog.title('Sữa tươi') });
    // Lần sau chọn sẵn lô vừa đếm.
    expect((within(dialog).getByRole('radio', { name: /L02/ }) as HTMLInputElement).checked).toBe(
      true,
    );
    await user.click(within(dialog).getByRole('radio', { name: f.lotDialog.newLot }));
    await user.click(within(dialog).getByRole('button', { name: f.lotDialog.confirm }));
    expect(within(dialog).getByRole('alert').textContent).toBe(f.lotDialog.pickError);
    await user.type(within(dialog).getByLabelText(f.lotDialog.lotNo), 'L09');
    await user.type(within(dialog).getByLabelText(f.lotDialog.expiry), '2027-06-30');
    await user.click(within(dialog).getByRole('button', { name: f.lotDialog.confirm }));
    await waitFor(() => expect(scans(calls)).toHaveLength(2));
    expect(scans(calls)[1]!.body).toEqual({
      barcode: '8934673000017',
      qty_milli: 1000,
      lot_no: 'L09',
      expiry_date: '2027-06-30',
    });
  });

  it('hộp chọn lô đếm mù: thiếu stocktake.balance thì không hiện tồn từng lô; có thì hiện', async () => {
    fakeApi(stocktake([]));
    const view = renderPage(COUNTER);
    await screen.findByText(f.noLines);
    scan('8934673000017');
    let dialog = await screen.findByRole('dialog', { name: f.lotDialog.title('Sữa tươi') });
    await within(dialog).findByRole('radio', { name: /L02/ });
    expect(dialog.querySelector('[data-lot-qty]')).toBeNull();
    expect(dialog.textContent).not.toMatch(/\d+ hộp/);
    view.unmount();

    renderPage(MANAGER);
    await screen.findByText(f.noLines);
    scan('8934673000017');
    dialog = await screen.findByRole('dialog', { name: f.lotDialog.title('Sữa tươi') });
    await within(dialog).findByRole('radio', { name: /L02/ });
    expect([...dialog.querySelectorAll('[data-lot-qty]')].map((e) => e.textContent)).toEqual([
      '4 hộp',
      '2 hộp',
    ]);
  });

  it('sửa số đếm gửi PATCH; xoá trắng là chưa đếm', async () => {
    const calls = fakeApi(stocktake([blind(coca)]), {
      'PATCH /api/v1/stocktakes/st1/lines/l1': () => stocktake([blind(coca)]),
    });
    renderPage(COUNTER);
    await screen.findByText('Coca lon');
    const user = userEvent.setup();
    const input = within(rowOf('Coca lon')).getByLabelText(f.counted);
    await user.clear(input);
    await user.type(input, '12,5{Enter}');
    await waitFor(() =>
      expect(calls.filter((c) => c.method === 'PATCH').map((c) => c.body)).toEqual([
        { counted_qty_milli: 12500 },
      ]),
    );
    await user.clear(input);
    await user.tab();
    await waitFor(() =>
      expect(calls.filter((c) => c.method === 'PATCH').map((c) => c.body)).toEqual([
        { counted_qty_milli: 12500 },
        { counted_qty_milli: null },
      ]),
    );
  });

  it('có stocktake.balance: hiện tồn hệ thống, chênh lệch màu, lọc Lệch / Chưa đếm', async () => {
    fakeApi(stocktake([coca, milk, bread]));
    renderPage(MANAGER);
    await screen.findByText('Coca lon');
    expect(screen.getByRole('columnheader', { name: f.system })).toBeTruthy();
    const diffCell = within(rowOf('Coca lon')).getByText('-2 lon');
    expect(diffCell.className).toContain('text-red');
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: f.filter.diff }));
    expect(screen.queryByText('Sữa tươi')).toBeNull();
    expect(screen.getByText('Coca lon')).toBeTruthy();
    await user.click(screen.getByRole('button', { name: f.filter.uncounted }));
    expect(screen.getByText('Bánh mì')).toBeTruthy();
    expect(screen.queryByText('Coca lon')).toBeNull();
  });

  it('Cân bằng kho hỏi xác nhận với số dòng lệch', async () => {
    const calls = fakeApi(stocktake([coca, milk, bread]), {
      'POST /api/v1/stocktakes/st1/balance': () =>
        stocktake([coca, milk, bread], {
          status: 'balanced',
          balanced_at: '2026-11-26T09:00:00.000Z',
        }),
    });
    renderPage(MANAGER);
    await screen.findByText('Coca lon');
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: f.balance }));
    const dialog = await screen.findByRole('alertdialog');
    expect(within(dialog).getByText(f.balanceBody(1, 2))).toBeTruthy();
    expect(calls.some((c) => c.path.endsWith('/balance'))).toBe(false);
    await user.click(within(dialog).getByRole('button', { name: f.balance }));
    await waitFor(() => expect(calls.some((c) => c.path.endsWith('/balance'))).toBe(true));
    expect(await screen.findByText(f.readOnlyBalanced)).toBeTruthy();
    expect(screen.queryByRole('button', { name: f.balance })).toBeNull();
    expect(screen.queryByLabelText(f.counted)).toBeNull();
  });
});
