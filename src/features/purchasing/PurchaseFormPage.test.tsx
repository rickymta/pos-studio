import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider, useLocation } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { PurchaseFormPage } from './PurchaseFormPage';

const f = t.purchasing.form;

const ALL = [
  'purchase.create',
  'purchase.complete',
  'purchase.edit_cost',
  'purchase.return',
  'product.view',
  'product.view_cost',
];

type Line = Record<string, unknown>;

const coca: Line = {
  id: 'l1',
  product_id: 'p1',
  sku: 'SP000001',
  product_name: 'Coca lon',
  track_lot: false,
  unit_id: 'u1',
  unit_name: 'lon',
  factor_milli: 1000,
  qty_milli: 1000,
  unit_price: 8000,
  discount: 0,
  line_total: 8000,
  lot_no: null,
  expiry_date: null,
};

const milk: Line = {
  id: 'l2',
  product_id: 'p2',
  sku: 'SP000002',
  product_name: 'Sữa tươi',
  track_lot: true,
  unit_id: 'u3',
  unit_name: 'hộp',
  factor_milli: 1000,
  qty_milli: 2000,
  unit_price: 30000,
  discount: 0,
  line_total: 60000,
  lot_no: null,
  expiry_date: null,
};

function order(lines: Line[], extra: Record<string, unknown> = {}) {
  const subtotal = lines.reduce((s, l) => s + ((l.line_total as number | undefined) ?? 0), 0);
  return {
    id: 'po1',
    code: 'PN000001',
    status: 'draft',
    supplier_id: 's1',
    supplier_name: 'NCC Một',
    subtotal,
    discount: 0,
    total: subtotal,
    paid: 0,
    paid_method: 'cash',
    debt: subtotal,
    note: '',
    lines,
    created_by_name: 'Chủ',
    created_at: '2026-11-26T08:00:00.000Z',
    completed_at: null,
    ...extra,
  };
}

const unit = (id: string, name: string, factor: number, forPurchase = true) => ({
  id,
  name,
  factor_milli: factor,
  sale_price: 10000,
  last_purchase_price: 8000,
  for_sale: true,
  for_purchase: forPurchase,
  is_default_sale: factor === 1000,
  is_default_purchase: factor === 1000,
  barcodes: [],
  sort: 0,
});

const products: Record<string, unknown> = {
  p1: {
    id: 'p1',
    sku: 'SP000001',
    name: 'Coca lon',
    base_unit: 'lon',
    track_lot: false,
    units: [unit('u1', 'lon', 1000), unit('u2', 'thùng', 24000), unit('u9', 'lốc', 6000, false)],
  },
  p2: {
    id: 'p2',
    sku: 'SP000002',
    name: 'Sữa tươi',
    base_unit: 'hộp',
    track_lot: true,
    units: [unit('u3', 'hộp', 1000)],
  },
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

function fakeApi(initial: ReturnType<typeof order>, handlers: Record<string, () => unknown> = {}) {
  const calls: Call[] = [];
  let current = initial;
  const fn = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
    calls.push({ method, path: url.pathname, body });
    const key = `${method} ${url.pathname}`;
    const h = handlers[key];
    if (h) {
      const out = h();
      if (out instanceof Response) return Promise.resolve(out);
      current = out as typeof current;
      return Promise.resolve(json(200, out));
    }
    if (key === 'GET /api/v1/purchases/po1') return Promise.resolve(json(200, current));
    if (method === 'PATCH' && url.pathname.startsWith('/api/v1/purchases/po1'))
      return Promise.resolve(json(200, current));
    const m = /^\/api\/v1\/products\/(\w+)$/.exec(url.pathname);
    if (m && products[m[1]!]) return Promise.resolve(json(200, products[m[1]!]));
    if (url.pathname === '/api/v1/suppliers')
      return Promise.resolve(
        json(200, {
          items: [
            { id: 's1', code: 'NCC1', name: 'NCC Một', phone: '', address: '', note: '' },
            { id: 's2', code: 'NCC2', name: 'NCC Hai', phone: '', address: '', note: '' },
          ],
          next_cursor: null,
        }),
      );
    if (url.pathname === '/api/v1/products')
      return Promise.resolve(json(200, { items: [], next_cursor: null }));
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', fn);
  return calls;
}

function Where() {
  const loc = useLocation();
  return <div data-testid="where">{loc.pathname + loc.search}</div>;
}

function renderPage(permissions: string[] = ALL) {
  useSession.setState({ permissions });
  const router = createMemoryRouter(
    [
      { path: '/purchases/:id', element: <PurchaseFormPage /> },
      { path: '/purchase-returns/new', element: <Where /> },
    ],
    { initialEntries: ['/purchases/po1'] },
  );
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

const rowOf = (name: string) => screen.getByText(name).closest('tr')!;

afterEach(() => vi.unstubAllGlobals());

describe('PurchaseFormPage', () => {
  it('quét mã gọi POST /scans và hiện dòng', async () => {
    const calls = fakeApi(order([]), {
      'POST /api/v1/purchases/po1/scans': () => order([coca]),
    });
    renderPage();
    await screen.findByText(f.noLines);
    scan('8935049500469');
    expect(await screen.findByText('Coca lon')).toBeTruthy();
    expect(calls.find((c) => c.path === '/api/v1/purchases/po1/scans')?.body).toEqual({
      barcode: '8935049500469',
      qty_milli: 1000,
    });
  });

  it('sửa số lượng tự lưu bằng PATCH dòng (debounce); đơn vị chỉ gồm đơn vị nhập', async () => {
    const calls = fakeApi(order([coca]));
    renderPage();
    await screen.findByText('Coca lon');
    const row = rowOf('Coca lon');
    const unitSelect = within(row).getByLabelText(f.unit);
    await waitFor(() =>
      expect(
        within(unitSelect)
          .getAllByRole('option')
          .map((o) => o.textContent),
      ).toEqual(['lon', 'thùng']),
    );
    const user = userEvent.setup();
    const qty = within(row).getByLabelText(f.qty);
    await user.clear(qty);
    await user.type(qty, '3');
    // Thành tiền tính ngay ở máy theo cách làm tròn của backend.
    expect(within(row).getByText('24.000đ')).toBeTruthy();
    await waitFor(() =>
      expect(calls.filter((c) => c.method === 'PATCH')).toEqual([
        { method: 'PATCH', path: '/api/v1/purchases/po1/lines/l1', body: { qty_milli: 3000 } },
      ]),
    );
  });

  it('dòng hàng theo lô thiếu hạn dùng bị tô đỏ và nút Hoàn thành báo lỗi', async () => {
    const calls = fakeApi(order([coca, milk]));
    renderPage();
    await screen.findByText('Sữa tươi');
    expect(rowOf('Sữa tươi').getAttribute('data-invalid')).toBe('true');
    expect(rowOf('Coca lon').getAttribute('data-invalid')).toBeNull();
    // Hàng không theo lô không có ô hạn dùng.
    expect(within(rowOf('Coca lon')).queryByLabelText(f.expiry)).toBeNull();
    expect(within(rowOf('Sữa tươi')).getByLabelText(f.expiry).getAttribute('aria-invalid')).toBe(
      'true',
    );

    await userEvent.setup().click(screen.getByRole('button', { name: f.complete }));
    expect((await screen.findByRole('alert')).textContent).toBe(f.errors.missingExpiry);
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(calls.some((c) => c.path.endsWith('/complete'))).toBe(false);
  });

  it('Hoàn thành hỏi xác nhận rồi mới gửi', async () => {
    const calls = fakeApi(order([coca]), {
      'POST /api/v1/purchases/po1/complete': () =>
        order([coca], { status: 'completed', completed_at: '2026-11-26T09:00:00.000Z' }),
    });
    renderPage();
    await screen.findByText('Coca lon');
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: f.complete }));
    const dialog = await screen.findByRole('alertdialog');
    expect(calls.some((c) => c.path.endsWith('/complete'))).toBe(false);
    await user.click(within(dialog).getByRole('button', { name: f.complete }));
    await waitFor(() => expect(calls.some((c) => c.path.endsWith('/complete'))).toBe(true));
    expect(await screen.findByRole('button', { name: f.returnGoods })).toBeTruthy();
  });

  it('ẩn cột giá khi thiếu product.view_cost; khoá đơn giá khi thiếu purchase.edit_cost', async () => {
    const hidden = { ...coca, unit_price: undefined, discount: undefined, line_total: undefined };
    fakeApi(
      order([hidden], {
        subtotal: undefined,
        discount: undefined,
        total: undefined,
        paid: undefined,
        debt: undefined,
      }),
    );
    const view = renderPage(['purchase.create', 'purchase.complete', 'product.view']);
    await screen.findByText('Coca lon');
    expect(screen.getByRole('columnheader', { name: f.qty })).toBeTruthy();
    expect(screen.queryByRole('columnheader', { name: f.unitPrice })).toBeNull();
    expect(screen.queryByRole('columnheader', { name: f.lineTotal })).toBeNull();
    expect(screen.queryByLabelText(f.paid)).toBeNull();
    // Hoàn thành cần cả product.view_cost.
    expect(screen.queryByRole('button', { name: f.complete })).toBeNull();
    view.unmount();

    fakeApi(order([coca]));
    renderPage(['purchase.create', 'purchase.complete', 'product.view', 'product.view_cost']);
    await screen.findByText('Coca lon');
    const row = rowOf('Coca lon');
    expect(screen.getByRole('columnheader', { name: f.unitPrice })).toBeTruthy();
    expect((within(row).getByLabelText(f.unitPrice) as HTMLInputElement).disabled).toBe(true);
    expect((within(row).getByLabelText(f.discount) as HTMLInputElement).disabled).toBe(true);
    expect((within(row).getByLabelText(f.qty) as HTMLInputElement).disabled).toBe(false);
    expect(screen.getByRole('button', { name: f.complete })).toBeTruthy();
  });

  it('phiếu Completed hiển thị chỉ đọc và có nút Trả hàng NCC', async () => {
    fakeApi(
      order([coca, { ...milk, expiry_date: '2027-01-31', lot_no: 'L01' }], {
        status: 'completed',
        completed_at: '2026-11-26T09:00:00.000Z',
      }),
    );
    renderPage();
    await screen.findByText('Coca lon');
    expect(screen.queryByRole('combobox')).toBeNull();
    expect(screen.queryByLabelText(f.qty)).toBeNull();
    expect(screen.queryByRole('button', { name: f.complete })).toBeNull();
    expect(screen.queryByRole('button', { name: f.removeLine })).toBeNull();
    expect(screen.getByText('31/01/2027')).toBeTruthy();
    await userEvent.setup().click(screen.getByRole('button', { name: f.returnGoods }));
    expect((await screen.findByTestId('where')).textContent).toBe(
      '/purchase-returns/new?supplier=s1&order=po1',
    );
  });

  it('In phiếu A4: không có cột đơn giá khi DTO không có giá (thu_kho không view_cost)', async () => {
    const p = t.purchasing.print;
    const strip = (l: Line): Line => {
      const copy = { ...l };
      delete copy.unit_price;
      delete copy.discount;
      delete copy.line_total;
      return copy;
    };
    const noPrice = {
      ...order([strip(coca), strip({ ...milk, lot_no: 'L01', expiry_date: '2027-03-01' })], {
        status: 'completed',
        completed_at: '2026-11-26T09:00:00.000Z',
      }),
    } as Record<string, unknown>;
    for (const k of ['subtotal', 'discount', 'total', 'paid', 'debt']) delete noPrice[k];
    fakeApi(noPrice as ReturnType<typeof order>, {
      'GET /api/v1/settings/store': () =>
        json(200, { store_id: 'st', name: 'Tạp hoá An', address: 'Q1', phone: '0909' }),
    });
    const print = vi.spyOn(window, 'print').mockImplementation(() => {});
    renderPage(['purchase.create', 'product.view']);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: p.button }));
    await waitFor(() => expect(print).toHaveBeenCalled());

    const root = document.getElementById('print-root')!;
    const sheet = within(root).getByTestId('purchase-sheet');
    expect(within(sheet).getByText(p.title)).toBeTruthy();
    expect(within(sheet).getByText('Tạp hoá An')).toBeTruthy();
    expect(within(sheet).getByText(`${p.supplier}: NCC Một`)).toBeTruthy();
    expect(within(sheet).getByText('Coca lon')).toBeTruthy();
    expect(within(sheet).getByText('L01 · 01/03/2027')).toBeTruthy();
    const headers = within(sheet)
      .getAllByRole('columnheader')
      .map((h) => h.textContent);
    expect(headers).toEqual([p.index, p.product, p.unit, p.qty, p.lot]);
    expect(within(sheet).queryByText(p.unitPrice)).toBeNull();
    expect(within(sheet).queryByText(p.debt)).toBeNull();
    print.mockRestore();
  });

  it('Xem trước phiếu nhập có giá: cột đơn giá, thành tiền và còn nợ', async () => {
    const p = t.purchasing.print;
    fakeApi(order([coca, milk], { paid: 18000, debt: 50000 }), {
      'GET /api/v1/settings/store': () =>
        json(200, { store_id: 'st', name: 'Tạp hoá An', address: '', phone: '' }),
    });
    renderPage();
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: p.preview }));
    const dialog = await screen.findByRole('dialog');
    const sheet = within(dialog).getByTestId('purchase-sheet');
    expect(within(sheet).getByText(p.draft)).toBeTruthy();
    expect(within(sheet).getByText(p.unitPrice)).toBeTruthy();
    expect(within(sheet).getByText('60.000đ')).toBeTruthy();
    expect(within(sheet).getByText(p.debt).nextSibling?.textContent).toBe('50.000đ');
  });
});
