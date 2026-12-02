import { act, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { EventsBridge } from '@/lib/api/EventsBridge';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { FakeWebSocket } from '@/test/FakeWebSocket';
import { OverviewPage } from './OverviewPage';
import { formatPct, marginPct, pctChange } from './reportModel';

const o = t.overview;

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const totals = (net: number, extra: Record<string, number> = {}) => ({
  sales: net,
  discount: 0,
  gross: net,
  invoice_count: 5,
  returns: 0,
  return_count: 0,
  net,
  ...extra,
});

const days = Array.from({ length: 30 }, (_, i) => {
  const d = String(i + 1).padStart(2, '0');
  return {
    period: { key: `2026-11-${d}`, label: `${d}/11`, start: '', end: '' },
    invoice_count: 3,
    return_count: 0,
    sales: 100_000 + i * 1000,
    returns: 0,
    net: 100_000 + i * 1000,
  };
});

const lowStock = {
  count: 2,
  top: [
    {
      product_id: 'p2',
      sku: 'SP000002',
      name: 'Gạo ST25',
      base_unit: 'kg',
      track_lot: false,
      qty_milli: 350,
      min_stock_milli: 5000,
      below_min: true,
      display_units: [{ name: 'kg', factor_milli: 1000 }],
    },
  ],
};

const shift = {
  id: 'sh1',
  device_id: 'd1',
  device_name: 'Quầy 1',
  opened_at: '2026-11-30T01:00:00.000Z',
  opened_by_name: 'Thu ngân',
  opening_cash: 500_000,
  handed_to_store_fund: 0,
  note: '',
  totals: {
    cash_payments: 0,
    cash_receipts: 0,
    expected_cash: 707_000,
    invoice_count: 5,
    transfer_payments: 0,
    transfer_receipts: 0,
  },
};

const OWNER = {
  today: totals(225_000, {
    sales: 250_000,
    returns: 25_000,
    return_count: 1,
    cogs: 180_000,
    profit: 45_000,
  }),
  yesterday: totals(200_000, { cogs: 150_000, profit: 50_000 }),
  last_30_days: days,
  low_stock: lowStock,
  expiring: {
    expired_count: 1,
    expiring_count: 0,
    threshold_days: 30,
    top: [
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
    ],
  },
  open_shifts: [shift],
};

/** Thu ngân: máy chính bỏ hẳn phần doanh thu (không có khoá today / last_30_days). */
const CASHIER = { low_stock: lowStock, open_shifts: [shift] };

function fakeApi(body: unknown) {
  const calls: string[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL) => {
      const url = new URL(String(input));
      calls.push(url.pathname);
      if (url.pathname === '/api/v1/reports/overview') return Promise.resolve(json(200, body));
      return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
    }),
  );
  return calls;
}

function renderPage(withEvents = false) {
  const router = createMemoryRouter([{ path: '/overview', element: <OverviewPage /> }], {
    initialEntries: ['/overview'],
  });
  return render(
    <ApiProvider baseUrl="http://x:47615" mode="main">
      {withEvents && <EventsBridge WebSocketImpl={FakeWebSocket.impl} />}
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

beforeEach(() => {
  FakeWebSocket.reset();
  useSession.setState(useSession.getInitialState(), true);
});
afterEach(() => vi.unstubAllGlobals());

describe('reportModel', () => {
  it('pctChange / formatPct / marginPct', () => {
    expect(formatPct(pctChange(225_000, 200_000)!)).toBe('+12,5%');
    expect(formatPct(pctChange(150_000, 200_000)!)).toBe('-25%');
    expect(formatPct(0)).toBe('0%');
    expect(pctChange(5, 0)).toBeNull();
    expect(pctChange(-50, -100)).toBe(50);
    expect(marginPct(45_000, 225_000)).toBe('20%');
    expect(marginPct(1, 0)).toBeNull();
  });
});

describe('OverviewPage', () => {
  it('chủ: đủ thẻ, so hôm qua +12,5%; thu ngân (không today): không có thẻ doanh thu, vẫn có hàng dưới mức', async () => {
    fakeApi(OWNER);
    const view = renderPage();
    const sales = await screen.findByRole('region', { name: o.todaySales });
    expect(within(sales).getByText('225.000đ')).toBeTruthy();
    expect(within(sales).getByText(o.vsYesterday('+12,5%'))).toBeTruthy();
    expect(within(sales).getByText(new RegExp(o.invoices(5)))).toBeTruthy();
    const profit = screen.getByRole('region', { name: o.todayProfit });
    expect(within(profit).getByText('45.000đ')).toBeTruthy();
    expect(within(profit).getByText(o.margin('20%'))).toBeTruthy();
    // Biểu đồ 30 cột.
    const chart = screen.getByRole('img', { name: o.chartAria });
    expect(chart.querySelectorAll('rect[data-bar]')).toHaveLength(30);
    const low = screen.getByRole('region', { name: o.lowStock });
    expect(within(low).getByText(/Gạo ST25/)).toBeTruthy();
    expect(within(low).getByText('0,35 kg')).toBeTruthy();
    expect(within(low).getByRole('link', { name: o.viewAll }).getAttribute('href')).toBe(
      '/stock?below_min=1',
    );
    const exp = screen.getByRole('region', { name: o.expiring });
    expect(within(exp).getByText(o.expiringCount(1, 0, 30))).toBeTruthy();
    expect(within(exp).getByRole('link', { name: o.viewAll }).getAttribute('href')).toBe(
      '/stock?tab=expiry',
    );
    const shifts = screen.getByRole('region', { name: o.openShifts });
    expect(within(shifts).getByRole('link', { name: 'Quầy 1' }).getAttribute('href')).toBe(
      '/shifts?id=sh1',
    );
    expect(within(shifts).getByText('707.000đ')).toBeTruthy();
    view.unmount();

    // Thu ngân: phần vắng mặt trong DTO thì không vẽ thẻ (không phải số 0).
    fakeApi(CASHIER);
    renderPage();
    expect(await screen.findByRole('region', { name: o.lowStock })).toBeTruthy();
    expect(screen.queryByRole('region', { name: o.todaySales })).toBeNull();
    expect(screen.queryByRole('region', { name: o.todayProfit })).toBeNull();
    expect(screen.queryByRole('img', { name: o.chartAria })).toBeNull();
    expect(screen.queryByRole('region', { name: o.expiring })).toBeNull();
    expect(screen.getByRole('region', { name: o.openShifts })).toBeTruthy();
  });

  it('có today nhưng không profit (thiếu report.profit) → không có thẻ lợi nhuận; DTO rỗng → thông báo', async () => {
    const { today, yesterday, last_30_days } = OWNER;
    const noProfit = { ...today } as Record<string, unknown>;
    delete noProfit.profit;
    delete noProfit.cogs;
    fakeApi({ today: noProfit, yesterday, last_30_days });
    const view = renderPage();
    await screen.findByRole('region', { name: o.todaySales });
    expect(screen.queryByRole('region', { name: o.todayProfit })).toBeNull();
    view.unmount();

    fakeApi({});
    renderPage();
    expect(await screen.findByText(o.empty)).toBeTruthy();
  });

  it('sự kiện invoice.changed → GET /reports/overview gọi lại', async () => {
    useSession.setState({ deviceToken: 'd1', sessionToken: 's1', permissions: [] });
    const calls = fakeApi(OWNER);
    renderPage(true);
    await screen.findByRole('region', { name: o.todaySales });
    const overviewCalls = () => calls.filter((p) => p === '/api/v1/reports/overview').length;
    expect(overviewCalls()).toBe(1);
    const ws = FakeWebSocket.last();
    act(() => {
      ws.open();
      ws.receive({ kind: 'ready', device_id: 'd1', seq: 1, server_app_version: '0.1.0' });
      ws.receive({ kind: 'invoice.changed', ids: ['i1'], seq: 2, at: '', truncated: false });
    });
    await waitFor(() => expect(overviewCalls()).toBe(2));
  });
});
