import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { StockPage } from './StockPage';

const s = t.stock;

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const water = {
  product_id: 'p1',
  sku: 'SP000001',
  name: 'Nước suối',
  base_unit: 'chai',
  track_lot: false,
  qty_milli: 234000,
  min_stock_milli: 24000,
  below_min: false,
  value: 1170000,
  unit_cost: 5000,
  display_units: [
    { name: 'thùng', factor_milli: 24000 },
    { name: 'chai', factor_milli: 1000 },
  ],
};

const rice = {
  product_id: 'p2',
  sku: 'SP000002',
  name: 'Gạo ST25',
  base_unit: 'kg',
  track_lot: false,
  qty_milli: 350,
  min_stock_milli: 5000,
  below_min: true,
  value: 7000,
  unit_cost: 20000,
  display_units: [{ name: 'kg', factor_milli: 1000 }],
};

function withoutCost<T extends Record<string, unknown>>(row: T) {
  const rest: Record<string, unknown> = { ...row };
  delete rest.value;
  delete rest.unit_cost;
  return rest;
}

const expiring = [
  {
    product_id: 'p3',
    sku: 'SP000003',
    name: 'Sữa chua',
    lot_id: 'lot1',
    lot_no: 'L01',
    expiry_date: '2026-11-21',
    qty_milli: 6000,
    days_left: -5,
    base_unit: 'hũ',
    display_units: [{ name: 'hũ', factor_milli: 1000 }],
  },
  {
    product_id: 'p4',
    sku: 'SP000004',
    name: 'Bánh quy',
    lot_id: 'lot2',
    lot_no: null,
    expiry_date: '2026-12-06',
    qty_milli: 30000,
    days_left: 10,
    base_unit: 'gói',
    display_units: [{ name: 'thùng', factor_milli: 24000 }],
  },
];

interface Call {
  method: string;
  path: string;
  query: Record<string, string>;
}

function fakeApi(cost = true) {
  const calls: Call[] = [];
  const fn = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    calls.push({
      method: init?.method ?? 'GET',
      path: url.pathname,
      query: Object.fromEntries(url.searchParams),
    });
    if (url.pathname === '/api/v1/stock') {
      const rows = url.searchParams.get('below_min_only') === 'true' ? [rice] : [water, rice];
      return Promise.resolve(
        json(200, { items: cost ? rows : rows.map(withoutCost), next_cursor: null }),
      );
    }
    if (url.pathname === '/api/v1/stock/expiring') return Promise.resolve(json(200, expiring));
    if (url.pathname === '/api/v1/exports/products.xlsx')
      return Promise.resolve(new Response(new Uint8Array([80, 75]), { status: 200 }));
    if (url.pathname === '/api/v1/categories' || url.pathname === '/api/v1/industries')
      return Promise.resolve(json(200, []));
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', fn);
  return calls;
}

function renderPage(permissions: string[], entry = '/stock') {
  useSession.setState({ permissions });
  const router = createMemoryRouter([{ path: '/stock', element: <StockPage /> }], {
    initialEntries: [entry],
  });
  return render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

const stockCalls = (calls: Call[]) => calls.filter((c) => c.path === '/api/v1/stock');

// jsdom không tính kích thước: cho khung cuộn cao 800px để bảng ảo dựng được các dòng.
beforeEach(() => {
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(800);
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(1200);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('StockPage', () => {
  it('?below_min=1 mở sẵn lọc dưới tối thiểu; ?tab=expiry mở thẻ Hạn dùng (liên kết từ Tổng quan)', async () => {
    const calls = fakeApi();
    const view = renderPage(['product.view'], '/stock?below_min=1');
    expect(await screen.findByText('Gạo ST25')).toBeTruthy();
    expect(stockCalls(calls)[0]!.query.below_min_only).toBe('true');
    expect(
      (screen.getByRole('checkbox', { name: s.belowMinOnly }) as HTMLInputElement).checked,
    ).toBe(true);
    view.unmount();

    renderPage(['product.view'], '/stock?tab=expiry');
    expect(await screen.findByText('Sữa chua')).toBeTruthy();
    expect(screen.getByRole('tab', { name: s.tabExpiry }).getAttribute('aria-selected')).toBe(
      'true',
    );
  });

  it('lọc dưới tối thiểu truyền below_min_only=true; tab Hạn dùng tô màu theo trạng thái', async () => {
    const calls = fakeApi();
    renderPage(['product.view', 'product.view_cost']);
    expect(await screen.findByText('9 thùng 18 chai')).toBeTruthy();
    expect(screen.getByText('0,35 kg')).toBeTruthy();
    expect(screen.getByText('1.170.000đ')).toBeTruthy();
    expect(screen.getByText(s.unitCost)).toBeTruthy();
    expect(stockCalls(calls)[0]!.query.below_min_only).toBeUndefined();

    const user = userEvent.setup();
    await user.click(screen.getByRole('checkbox', { name: s.belowMinOnly }));
    await waitFor(() => expect(screen.queryByText('Nước suối')).toBeNull());
    expect(stockCalls(calls).at(-1)!.query.below_min_only).toBe('true');
    expect(screen.getByText('Gạo ST25')).toBeTruthy();

    await user.click(screen.getByRole('tab', { name: s.tabExpiry }));
    const expired = (await screen.findByText('Sữa chua')).closest('tr')!;
    const soon = screen.getByText('Bánh quy').closest('tr')!;
    expect(expired.getAttribute('data-status')).toBe('expired');
    expect(expired.className).toContain('bg-red');
    expect(soon.getAttribute('data-status')).toBe('expiring');
    expect(soon.className).toContain('bg-amber');
    expect(within(expired).getByText(t.daysLeft(-5))).toBeTruthy();
    expect(within(soon).getByText(t.daysLeft(10))).toBeTruthy();
    expect(within(expired).getByText('21/11/2026')).toBeTruthy();
    // Số lượng theo đơn vị lớn kèm lẻ, như tab Tồn kho.
    expect(within(expired).getByText('6 hũ')).toBeTruthy();
    expect(within(soon).getByText('1 thùng 6 gói')).toBeTruthy();
    expect(calls.find((c) => c.path === '/api/v1/stock/expiring')?.query.include_expired).toBe(
      'true',
    );
  });

  it('thiếu product.view_cost thì ẩn giá vốn và giá trị', async () => {
    fakeApi(false);
    renderPage(['product.view']);
    expect(await screen.findByText('9 thùng 18 chai')).toBeTruthy();
    expect(screen.queryByText(s.unitCost)).toBeNull();
    expect(screen.queryByText(s.value)).toBeNull();
    expect(screen.queryByText('1.170.000đ')).toBeNull();
  });

  it('Xuất Excel tải /exports/products.xlsx và lưu file', async () => {
    const calls = fakeApi();
    const orig = { create: URL.createObjectURL, revoke: URL.revokeObjectURL };
    URL.createObjectURL = vi.fn(() => 'blob:x');
    URL.revokeObjectURL = vi.fn();
    const saved: string[] = [];
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
      this: HTMLAnchorElement,
    ) {
      saved.push(this.download);
    });
    try {
      renderPage(['product.view']);
      await screen.findByText('Nước suối');
      await userEvent.setup().click(screen.getByRole('button', { name: s.exportExcel }));
      await waitFor(() => expect(saved).toEqual([s.exportFileName]));
      expect(calls.some((c) => c.path === '/api/v1/exports/products.xlsx')).toBe(true);
    } finally {
      click.mockRestore();
      URL.createObjectURL = orig.create;
      URL.revokeObjectURL = orig.revoke;
    }
  });
});
