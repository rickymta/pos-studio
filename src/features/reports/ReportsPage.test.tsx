import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { EventsBridge } from '@/lib/api/EventsBridge';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { FakeWebSocket } from '@/test/FakeWebSocket';
import { formatBp } from './reportModel';
import { ReportsPage } from './ReportsPage';

const r = t.reports;

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const totals = (o: Record<string, number> = {}) => ({
  gross: 0,
  discount: 0,
  sales: 0,
  returns: 0,
  return_count: 0,
  net: 0,
  invoice_count: 0,
  ...o,
});

// Fixture "Coca": 3 hoá đơn, tiền hàng 1.290.000, giảm 40.000, doanh thu 1.250.000, trả 50.000.
const SALES_TOTALS = totals({
  gross: 1_290_000,
  discount: 40_000,
  sales: 1_250_000,
  returns: 50_000,
  return_count: 1,
  net: 1_200_000,
  invoice_count: 3,
  cogs: 900_000,
  profit: 300_000,
});

function salesReport(withPayments: boolean, withProfit = true) {
  const strip = (x: Record<string, unknown>) => {
    if (withProfit) return x;
    const rest = { ...x };
    delete rest.cogs;
    delete rest.profit;
    return rest;
  };
  return {
    from: '2026-11-03',
    to: '2026-11-04',
    group: 'day',
    totals: strip(SALES_TOTALS),
    series: [
      {
        period: { key: '2026-11-03', label: '03/11', start: '2026-11-03', end: '2026-11-03' },
        totals: strip(
          totals({
            sales: 750_000,
            net: 750_000,
            invoice_count: 2,
            cogs: 500_000,
            profit: 250_000,
          }),
        ),
      },
      {
        period: { key: '2026-11-04', label: '04/11', start: '2026-11-04', end: '2026-11-04' },
        totals: strip(
          totals({
            sales: 500_000,
            returns: 50_000,
            net: 450_000,
            invoice_count: 1,
            cogs: 400_000,
            profit: 50_000,
          }),
        ),
      },
    ],
    ...(withPayments
      ? {
          payments: {
            cash: 800_000,
            transfer: 300_000,
            debt: 150_000,
            refund_cash: 50_000,
            refund_transfer: 0,
            refund_debt: 0,
          },
        }
      : {}),
    by_cashier: [{ id: 'u1', name: 'Thu ngân A', totals: strip(SALES_TOTALS) }],
    by_device: [{ id: 'd1', name: 'Quầy 1', totals: strip(SALES_TOTALS) }],
  };
}

const PRODUCTS = {
  from: '2026-11-03',
  to: '2026-11-04',
  total_rows: 1,
  totals: totals({ sales: 1_250_000, net: 1_200_000 }),
  rows: [
    {
      id: 'p1',
      sku: 'SP000001',
      name: 'Coca lon',
      base_unit: 'lon',
      display_units: [
        { name: 'thùng', factor_milli: 24_000 },
        { name: 'lon', factor_milli: 1000 },
      ],
      sold_milli: 26_000,
      returned_milli: 0,
      net_milli: 26_000,
      sales: 1_250_000,
      returns: 0,
      net: 1_250_000,
    },
  ],
};

const qv = (qty_milli: number, value?: number) =>
  value === undefined ? { qty_milli } : { qty_milli, value };

function movement(withValue: boolean) {
  const v = (q: number, val: number) => qv(q, withValue ? val : undefined);
  return {
    from: '2026-11-03',
    to: '2026-11-04',
    next_cursor: null,
    items: [
      {
        product_id: 'p1',
        sku: 'SP000001',
        name: 'Coca lon',
        base_unit: 'lon',
        display_units: [
          { name: 'thùng', factor_milli: 24_000 },
          { name: 'lon', factor_milli: 1000 },
        ],
        opening: v(48_000, 384_000),
        purchase: v(24_000, 192_000),
        purchase_return: v(0, 0),
        sale: v(26_000, 208_000),
        sale_return: v(0, 0),
        adjust: v(0, 0),
        closing: v(46_000, 368_000),
        ...(withValue ? { cost_adjust: 0 } : {}),
      },
    ],
    totals: {
      opening: v(48_000, 384_000),
      purchase: v(24_000, 192_000),
      purchase_return: v(0, 0),
      sale: v(26_000, 208_000),
      sale_return: v(0, 0),
      adjust: v(0, 0),
      closing: v(46_000, 368_000),
      ...(withValue ? { cost_adjust: 0 } : {}),
    },
  };
}

const DEBTS = {
  from: '2026-11-03',
  to: '2026-11-04',
  party: 'customer',
  rows: [
    {
      id: 'c1',
      code: 'KH000001',
      name: 'Chị Lan',
      phone: '0901',
      opening: 100_000,
      increase: 150_000,
      decrease: 50_000,
      closing: 200_000,
    },
  ],
  totals: { opening: 100_000, increase: 150_000, decrease: 50_000, closing: 200_000 },
};

interface Opts {
  payments?: boolean;
  profit?: boolean;
  movementValue?: boolean;
}

function fakeApi(opts: Opts = {}) {
  const calls: URL[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL) => {
      const url = new URL(String(input));
      calls.push(url);
      const p = url.pathname;
      if (p === '/api/v1/reports/sales') {
        const filtered = url.searchParams.has('category_id');
        return Promise.resolve(
          json(200, salesReport(!filtered && opts.payments !== false, opts.profit !== false)),
        );
      }
      if (p === '/api/v1/reports/products') return Promise.resolve(json(200, PRODUCTS));
      if (p === '/api/v1/reports/stock-movement')
        return Promise.resolve(json(200, movement(Boolean(opts.movementValue))));
      if (p === '/api/v1/reports/debts') return Promise.resolve(json(200, DEBTS));
      if (p === '/api/v1/reports/shifts')
        return Promise.resolve(json(200, { from: '', to: '', rows: [] }));
      if (p === '/api/v1/reports/sales.xlsx') {
        return Promise.resolve(
          new Response(new Blob(['xlsx']), {
            status: 200,
            headers: {
              'Content-Type': 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
              'Content-Disposition': 'attachment; filename="doanh-thu_2026-11-03_2026-11-04.xlsx"',
            },
          }),
        );
      }
      if (p === '/api/v1/shifts')
        return Promise.resolve(json(200, { items: [], next_cursor: null }));
      if (p === '/api/v1/industries')
        return Promise.resolve(json(200, [{ id: 'i1', name: 'Tạp hoá' }]));
      if (p === '/api/v1/categories')
        return Promise.resolve(
          json(200, [{ id: 'c1', name: 'Nước ngọt', industry_id: 'i1', parent_id: null, sort: 0 }]),
        );
      return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
    }),
  );
  return calls;
}

const OWNER = [
  'report.sales',
  'report.profit',
  'product.view',
  'product.view_cost',
  'partner.view',
  'cash.shift',
  'cash.view_all_shifts',
];

function login(permissions: string[]) {
  useSession.setState({ deviceToken: 'd1', sessionToken: 's1', permissions });
}

function renderPage(path: string, withEvents = false) {
  const router = createMemoryRouter([{ path: '/reports', element: <ReportsPage /> }], {
    initialEntries: [path],
  });
  const view = render(
    <ApiProvider baseUrl="http://x:47615" mode="main">
      {withEvents && <EventsBridge WebSocketImpl={FakeWebSocket.impl} />}
      <RouterProvider router={router} />
    </ApiProvider>,
  );
  return { router, ...view };
}

const tabNames = () => screen.getAllByRole('tab').map((el) => el.textContent);
const RANGE = 'from=2026-11-03&to=2026-11-04';

beforeEach(() => {
  FakeWebSocket.reset();
  useSession.setState(useSession.getInitialState(), true);
});
afterEach(() => vi.unstubAllGlobals());

describe('ReportsPage', () => {
  it('chỉ hiện tab theo quyền: thu_kho chỉ Xuất nhập tồn và Công nợ; vai trò report.sales không có tab Lợi nhuận', async () => {
    fakeApi();
    login(['product.view', 'product.view_cost', 'partner.view', 'purchase.create']);
    const a = renderPage('/reports');
    expect(tabNames()).toEqual([r.tabs.movement, r.tabs.debts]);
    // Tab đầu được chọn mặc định.
    await screen.findAllByText('Coca lon');
    a.unmount();

    login(['report.sales']);
    const b = renderPage('/reports?tab=profit');
    expect(tabNames()).toEqual([r.tabs.sales, r.tabs.products]);
    // ?tab=profit không có quyền → về tab đầu.
    expect(screen.getByRole('tab', { name: r.tabs.sales }).getAttribute('aria-selected')).toBe(
      'true',
    );
    await screen.findByRole('group', { name: r.sales.net });
    b.unmount();

    login(OWNER);
    renderPage('/reports');
    expect(tabNames()).toEqual([
      r.tabs.sales,
      r.tabs.profit,
      r.tabs.products,
      r.tabs.movement,
      r.tabs.debts,
      r.tabs.shifts,
    ]);
  });

  it('không có quyền nào → thông báo', () => {
    fakeApi();
    login(['sale.sell']);
    renderPage('/reports');
    expect(screen.getByText(r.noTabs)).toBeTruthy();
  });

  it('Doanh thu: số tổng khớp fixture, lọc danh mục ẩn phương thức thanh toán kèm giải thích', async () => {
    const calls = fakeApi();
    login(OWNER);
    const view = renderPage(`/reports?tab=sales&${RANGE}`);
    const stat = async (name: string) => within(await screen.findByRole('group', { name }));
    expect((await stat(r.sales.gross)).getByText('1.290.000đ')).toBeTruthy();
    expect((await stat(r.sales.discount)).getByText('40.000đ')).toBeTruthy();
    expect((await stat(r.sales.sales)).getByText('1.250.000đ')).toBeTruthy();
    expect((await stat(r.sales.returns)).getByText('50.000đ')).toBeTruthy();
    expect((await stat(r.sales.net)).getByText('1.200.000đ')).toBeTruthy();
    expect((await stat(r.sales.invoiceCount)).getByText('3')).toBeTruthy();
    expect((await stat(r.sales.avg)).getByText('416.667đ')).toBeTruthy();
    // Biểu đồ 2 kỳ, dòng tổng.
    expect(
      screen.getByRole('img', { name: r.sales.chartAria }).querySelectorAll('rect[data-bar]'),
    ).toHaveLength(2);
    expect(within(screen.getByTestId('sales-total')).getByText('1.200.000đ')).toBeTruthy();
    const pay = screen.getByRole('region', { name: r.sales.payments });
    expect(within(pay).getByText('800.000đ')).toBeTruthy();
    expect(
      within(screen.getByRole('region', { name: r.sales.byCashier })).getByText('Thu ngân A'),
    ).toBeTruthy();
    const salesCall = calls.find((u) => u.pathname === '/api/v1/reports/sales')!;
    expect(salesCall.searchParams.get('from')).toBe('2026-11-03');
    expect(salesCall.searchParams.get('to')).toBe('2026-11-04');
    expect(salesCall.searchParams.get('group')).toBe('day');
    view.unmount();

    // Lọc danh mục: máy chính bỏ `payments`, giao diện ghi lý do.
    renderPage(`/reports?tab=sales&${RANGE}&category_id=c1`);
    const pay2 = await screen.findByRole('region', { name: r.sales.payments });
    expect(within(pay2).getByText(r.sales.paymentsHidden)).toBeTruthy();
    expect(within(pay2).queryByText('800.000đ')).toBeNull();
    expect(
      calls.some(
        (u) => u.pathname === '/api/v1/reports/sales' && u.searchParams.get('category_id') === 'c1',
      ),
    ).toBe(true);
  });

  it('Lợi nhuận: cùng một truy vấn doanh thu, biểu đồ hai chuỗi, lợi nhuận theo danh mục', async () => {
    const calls = fakeApi();
    login(OWNER);
    renderPage(`/reports?tab=profit&${RANGE}`);
    const profit = await screen.findByRole('group', { name: r.profit.profit });
    expect(within(profit).getByText('300.000đ')).toBeTruthy();
    expect(
      within(screen.getByRole('group', { name: r.profit.margin })).getByText('25%'),
    ).toBeTruthy();
    const chart = screen.getByRole('img', { name: r.profit.chartAria });
    expect(chart.querySelectorAll('circle')).toHaveLength(2);
    await screen.findByRole('region', { name: r.profit.byCategory });
    const salesCalls = calls.filter((u) => u.pathname === '/api/v1/reports/sales');
    // Bộ lọc dùng cùng key không lọc: một request.
    expect(salesCalls).toHaveLength(1);
    const byCat = calls.find((u) => u.pathname === '/api/v1/reports/products')!;
    expect(byCat.searchParams.get('group')).toBe('category');
    expect(byCat.searchParams.get('sort')).toBe('profit');
    expect(formatBp(2050)).toBe('20,5%');
  });

  it('Hàng bán chạy: không có tuỳ chọn sắp theo lợi nhuận khi thiếu report.profit', async () => {
    const calls = fakeApi({ profit: false });
    login(['report.sales']);
    const view = renderPage(`/reports?tab=products&${RANGE}&sort=profit`);
    await screen.findAllByText('Coca lon');
    const sort = screen.getByRole('combobox', { name: r.products.sort }) as HTMLSelectElement;
    const options = [...sort.options].map((o) => o.value);
    expect(options).toEqual(['qty', 'revenue']);
    // `sort=profit` trên URL bị bỏ qua: gửi revenue.
    expect(sort.value).toBe('revenue');
    const call = calls.find((u) => u.pathname === '/api/v1/reports/products')!;
    expect(call.searchParams.get('sort')).toBe('revenue');
    expect(call.searchParams.get('limit')).toBe('50');
    // Số lượng hiện theo đơn vị.
    expect(screen.getAllByText('1 thùng 2 lon').length).toBeGreaterThan(0);
    expect(screen.queryByRole('columnheader', { name: r.products.profit })).toBeNull();
    expect(screen.getByRole('img', { name: r.products.chartAria })).toBeTruthy();
    view.unmount();

    login(OWNER);
    renderPage(`/reports?tab=products&${RANGE}`);
    await screen.findAllByText('Coca lon');
    const sort2 = screen.getByRole('combobox', { name: r.products.sort }) as HTMLSelectElement;
    expect([...sort2.options].map((o) => o.value)).toEqual(['qty', 'revenue', 'profit']);
    expect(screen.getByRole('columnheader', { name: r.products.profit })).toBeTruthy();
  });

  it('Xuất nhập tồn: không có cột giá trị khi DTO không có value; dòng tổng', async () => {
    fakeApi({ movementValue: false });
    login(['product.view']);
    const view = renderPage(`/reports?tab=movement&${RANGE}`);
    await screen.findAllByText('Coca lon');
    const total = screen.getByTestId('movement-total');
    expect(within(total).getByText(r.total)).toBeTruthy();
    expect(within(total).getByText('48')).toBeTruthy();
    expect(screen.queryByText(/384\.000đ/)).toBeNull();
    expect(screen.queryByRole('columnheader', { name: r.movement.costAdjust })).toBeNull();
    expect(screen.getAllByText('2 thùng').length).toBeGreaterThan(0);
    view.unmount();

    fakeApi({ movementValue: true });
    login(['product.view', 'product.view_cost']);
    renderPage(`/reports?tab=movement&${RANGE}`);
    await screen.findAllByText('Coca lon');
    expect(screen.getAllByText('384.000đ').length).toBe(2);
    expect(screen.getByRole('columnheader', { name: r.movement.costAdjust })).toBeTruthy();
  });

  it('Công nợ: bảng và link khách; không có NCC khi thiếu product.view_cost', async () => {
    fakeApi();
    login(['partner.view']);
    renderPage(`/reports?tab=debts&${RANGE}`);
    const link = await screen.findByRole('link', { name: 'Chị Lan' });
    expect(link.getAttribute('href')).toBe('/customers?id=c1');
    const party = screen.getByRole('combobox', { name: r.debts.party }) as HTMLSelectElement;
    expect([...party.options].map((o) => o.value)).toEqual(['customer']);
  });

  it('Excel: bấm → GET …/sales.xlsx với đúng from/to/group/bộ lọc, lưu đúng tên file', async () => {
    const calls = fakeApi();
    login(OWNER);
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
      renderPage(`/reports?tab=sales&${RANGE}&group=week&cashier_id=u1`);
      await screen.findByRole('group', { name: r.sales.net });
      fireEvent.click(screen.getByRole('button', { name: r.exportExcel }));
      await waitFor(() => expect(saved).toEqual(['doanh-thu_2026-11-03_2026-11-04.xlsx']));
      const x = calls.find((u) => u.pathname === '/api/v1/reports/sales.xlsx')!;
      expect(Object.fromEntries(x.searchParams)).toEqual({
        from: '2026-11-03',
        to: '2026-11-04',
        group: 'week',
        cashier_id: 'u1',
      });
    } finally {
      click.mockRestore();
      URL.createObjectURL = orig.create;
      URL.revokeObjectURL = orig.revoke;
    }
  });

  it('stale sau sự kiện → hiện "Có số liệu mới", bấm Làm mới mới gọi lại API', async () => {
    const calls = fakeApi();
    login(OWNER);
    renderPage(`/reports?tab=sales&${RANGE}`, true);
    await screen.findByRole('group', { name: r.sales.net });
    const salesCalls = () => calls.filter((u) => u.pathname === '/api/v1/reports/sales').length;
    expect(salesCalls()).toBe(1);
    expect(screen.queryByText(r.stale)).toBeNull();
    const ws = FakeWebSocket.last();
    act(() => {
      ws.open();
      ws.receive({ kind: 'ready', device_id: 'd1', seq: 1, server_app_version: '0.1.0' });
      ws.receive({ kind: 'invoice.changed', ids: ['i1'], seq: 2, at: '', truncated: false });
    });
    expect(await screen.findByText(r.stale)).toBeTruthy();
    // Không tự tải lại truy vấn nặng.
    await new Promise((res) => setTimeout(res, 250));
    expect(salesCalls()).toBe(1);
    fireEvent.click(screen.getByRole('button', { name: r.refresh }));
    await waitFor(() => expect(salesCalls()).toBe(2));
    await waitFor(() => expect(screen.queryByText(r.stale)).toBeNull());
  });

  it('tham số trên URL: tải lại trang giữ tab, khoảng ngày, bộ lọc', async () => {
    const calls = fakeApi();
    login(OWNER);
    const { router } = renderPage(
      '/reports?tab=products&from=2026-11-01&to=2026-11-30&by=category&sort=qty',
    );
    await screen.findAllByText('Coca lon');
    expect(screen.getByRole('tab', { name: r.tabs.products }).getAttribute('aria-selected')).toBe(
      'true',
    );
    expect((screen.getByLabelText(t.dateRange.from) as HTMLInputElement).value).toBe('2026-11-01');
    expect((screen.getByLabelText(t.dateRange.to) as HTMLInputElement).value).toBe('2026-11-30');
    expect((screen.getByRole('combobox', { name: r.products.by }) as HTMLSelectElement).value).toBe(
      'category',
    );
    const call = calls.find((u) => u.pathname === '/api/v1/reports/products')!;
    expect(call.searchParams.get('group')).toBe('category');
    expect(call.searchParams.get('sort')).toBe('qty');
    expect(call.searchParams.get('from')).toBe('2026-11-01');

    // Đổi bộ lọc ghi lên URL.
    fireEvent.change(screen.getByRole('combobox', { name: r.products.sort }), {
      target: { value: 'revenue' },
    });
    fireEvent.change(screen.getByLabelText(t.dateRange.to), { target: { value: '2026-11-15' } });
    const search = new URLSearchParams(router.state.location.search);
    expect(search.get('sort')).toBeNull();
    expect(search.get('to')).toBe('2026-11-15');
    expect(search.get('by')).toBe('category');

    // Đổi tab: bỏ tham số riêng của tab cũ, giữ khoảng ngày.
    fireEvent.mouseDown(screen.getByRole('tab', { name: r.tabs.debts }));
    await screen.findByRole('link', { name: 'Chị Lan' });
    const s2 = new URLSearchParams(router.state.location.search);
    expect(s2.get('tab')).toBe('debts');
    expect(s2.get('by')).toBeNull();
    expect(s2.get('from')).toBe('2026-11-01');
  });

  it('đổi tab bỏ ô tìm `q` (nghĩa khác nhau giữa các tab), giữ bộ lọc chung', async () => {
    const calls = fakeApi();
    login(OWNER);
    const { router } = renderPage(`/reports?tab=movement&${RANGE}&q=coca&category_id=c1`);
    await screen.findAllByText('Coca lon');
    fireEvent.mouseDown(screen.getByRole('tab', { name: r.tabs.debts }));
    await screen.findByRole('link', { name: 'Chị Lan' });
    const s = new URLSearchParams(router.state.location.search);
    expect(s.get('tab')).toBe('debts');
    expect(s.get('q')).toBeNull();
    const debts = calls.find((u) => u.pathname === '/api/v1/reports/debts')!;
    expect(debts.searchParams.get('q')).toBeNull();

    // Xuất nhập tồn → Hàng bán chạy: danh mục cùng nghĩa → giữ; q vẫn bỏ.
    fireEvent.mouseDown(screen.getByRole('tab', { name: r.tabs.movement }));
    await screen.findAllByText('Coca lon');
    act(() => {
      void router.navigate(`/reports?tab=movement&${RANGE}&q=coca&category_id=c1`);
    });
    fireEvent.mouseDown(screen.getByRole('tab', { name: r.tabs.products }));
    await waitFor(() =>
      expect(new URLSearchParams(router.state.location.search).get('tab')).toBe('products'),
    );
    const s3 = new URLSearchParams(router.state.location.search);
    expect(s3.get('q')).toBeNull();
    expect(s3.get('category_id')).toBe('c1');
  });
});
