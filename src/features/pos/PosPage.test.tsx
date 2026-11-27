import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import * as native from '@/lib/native';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useConnection } from '@/stores/connection';
import { useSession } from '@/stores/session';
import { PosPage } from './PosPage';
import { hitOf } from './pos.fixtures';
import { POS_STORAGE_KEY, activeTab, freshPosState, usePosStore } from './posStore';

vi.mock('@/lib/native', async (importOriginal) => {
  const orig = await importOriginal<typeof native>();
  return {
    ...orig,
    canPrint: vi.fn(() => true),
    printReceipt: vi.fn(() => Promise.resolve()),
    openCashDrawer: vi.fn(() => Promise.resolve()),
  };
});

const p = t.pos;

const OWNER = [
  'sale.sell',
  'sale.discount',
  'sale.customer_debt',
  'product.view',
  'product.edit_price',
  'partner.view',
  'cash.shift',
];
const CASHIER = ['sale.sell', 'sale.discount', 'product.view', 'partner.view', 'cash.shift'];

const COCA = '8935049500469';
const MILK = '8934673000011';

const milkUnit = {
  unit_id: 'u-hop',
  name: 'hộp',
  factor_milli: 1000,
  sale_price: 30000,
  is_default_sale: true,
};
const HITS: Record<string, ReturnType<typeof hitOf>> = {
  [COCA]: hitOf(),
  [MILK]: hitOf({
    product_id: 'p2',
    sku: 'SP000002',
    name: 'Sữa tươi',
    base_unit: 'hộp',
    track_lot: true,
    unit: milkUnit,
    units: [milkUnit],
  }),
};

const SHIFT = {
  id: 'sh1',
  device_id: 'd1',
  device_name: 'Quầy 1',
  opened_at: '2026-11-28T01:00:00.000Z',
  opened_by: 'u1',
  opened_by_name: 'Chủ',
  opening_cash: 0,
  handed_to_store_fund: 0,
  note: '',
  totals: {
    cash_payments: 0,
    cash_receipts: 0,
    expected_cash: 0,
    invoice_count: 0,
    transfer_payments: 0,
    transfer_receipts: 0,
  },
};

const PRINTER = {
  kind: 'network',
  address: '192.168.1.50:9100',
  system_name: '',
  paper: 'mm80',
  auto_print: true,
  open_drawer: true,
  copies: 1,
};

const CUSTOMER = {
  id: 'c1',
  code: 'KH000001',
  name: 'Chị Lan',
  phone: '0901234567',
  address: '',
  note: '',
  debt_balance: 0,
  updated_at: '2026-11-28T01:00:00.000Z',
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

interface FakeOpts {
  shift?: typeof SHIFT | null;
  /** Hành vi của `POST /invoices`. */
  invoice?: 'ok' | 'network' | 'stock' | 'price' | 'forbidden';
}

function fakeApi(opts: FakeOpts = {}) {
  const state = {
    shift: opts.shift === undefined ? SHIFT : opts.shift,
    invoice: opts.invoice ?? 'ok',
    /** Giá bán hiện tại trên máy chính theo `product_id` (khác giá lúc quét). */
    prices: {} as Record<string, number>,
  };
  const calls: Call[] = [];
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
    const path = url.pathname + url.search;
    calls.push({ method, path, body });
    const s = useSession.getState();
    if (url.pathname === '/api/v1/auth/me')
      return Promise.resolve(
        json(200, { user: s.user, permissions: s.permissions, discount_max_pct: s.discountMaxPct }),
      );
    if (url.pathname === '/api/v1/shifts/current') return Promise.resolve(json(200, state.shift));
    if (url.pathname === '/api/v1/shifts' && method === 'POST') {
      state.shift = { ...SHIFT, opening_cash: (body as { opening_cash: number }).opening_cash };
      return Promise.resolve(json(201, state.shift));
    }
    if (url.pathname === '/api/v1/settings/sales')
      return Promise.resolve(
        json(200, { allow_sell_beyond_stock: false, receipt: {}, scale: {}, vietqr: null }),
      );
    if (url.pathname === '/api/v1/settings/printer') return Promise.resolve(json(200, PRINTER));
    if (url.pathname === '/api/v1/sales/lookup' && url.searchParams.has('product_id')) {
      const pid = url.searchParams.get('product_id');
      const hit = Object.values(HITS).find((h) => h.product_id === pid)!;
      const price = state.prices[pid!] ?? hit.unit.sale_price;
      const unit = { ...hit.unit, sale_price: price };
      return Promise.resolve(json(200, { ...hit, unit, units: [unit] }));
    }
    if (url.pathname === '/api/v1/sales/lookup') {
      const hit = HITS[url.searchParams.get('code') ?? ''];
      return Promise.resolve(
        hit ? json(200, hit) : json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }),
      );
    }
    if (url.pathname === '/api/v1/customers' && method === 'POST') {
      const b = body as { name: string; phone: string };
      return Promise.resolve(
        json(201, { ...CUSTOMER, id: 'c9', code: 'KH000009', name: b.name, phone: b.phone }),
      );
    }
    if (url.pathname === '/api/v1/customers')
      return Promise.resolve(json(200, { items: [CUSTOMER], next_cursor: null }));
    if (url.pathname === '/api/v1/invoices' && method === 'POST') {
      if (state.invoice === 'network') return Promise.reject(new TypeError('Failed to fetch'));
      if (state.invoice === 'forbidden')
        return Promise.resolve(
          json(403, {
            code: 'PERMISSION_DENIED',
            message: 'Bạn không có quyền thực hiện thao tác này (sale.sell).',
            details: { permission: 'sale.sell' },
          }),
        );
      if (state.invoice === 'price') {
        state.invoice = 'ok';
        return Promise.resolve(
          json(409, {
            code: 'PRICE_CHANGED',
            message: 'Giá hàng đã thay đổi',
            details: {
              expected_total: (body as { expected_total: number }).expected_total,
              actual_total: 12000,
            },
          }),
        );
      }
      if (state.invoice === 'stock')
        return Promise.resolve(
          json(409, {
            code: 'STOCK_INSUFFICIENT',
            message: 'Hàng "Sữa tươi" không đủ tồn',
            details: {
              product_id: 'p2',
              product_name: 'Sữa tươi',
              available_milli: 3000,
              requested_milli: 5000,
            },
          }),
        );
      const req = body as { id: string; paid_cash: number };
      return Promise.resolve(
        json(201, { id: req.id, code: 'HD000001', replayed: false, paid_cash: req.paid_cash }),
      );
    }
    if (/^\/api\/v1\/invoices\/[^/]+\/receipt$/.test(url.pathname))
      return Promise.resolve(json(200, { code: 'HD000001' }));
    return Promise.resolve(json(200, { items: [], next_cursor: null }));
  });
  vi.stubGlobal('fetch', f);
  return { calls, state };
}

function login(permissions: string[], discountMaxPct: number) {
  useSession.setState({
    sessionToken: 'tok',
    permissions,
    discountMaxPct,
    user: {
      id: 'u1',
      username: 'chu',
      display_name: 'Chủ',
      role_id: 'r',
      role_name: 'r',
      active: true,
      has_pin: true,
    },
  });
}

function renderPos() {
  const router = createMemoryRouter(
    [
      { path: '/pos', element: <PosPage /> },
      { path: '/', element: <div>manage</div> },
    ],
    { initialEntries: ['/pos'] },
  );
  return render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

/** Máy quét: chuỗi phím rất nhanh rồi Enter, gửi thẳng lên `window`. */
function scan(code: string) {
  for (const key of [...code, 'Enter']) {
    window.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
  }
}

const lookups = (calls: Call[]) => calls.filter((c) => c.path.startsWith('/api/v1/sales/lookup'));
const invoicePosts = (calls: Call[]) =>
  calls.filter((c) => c.method === 'POST' && c.path === '/api/v1/invoices');
const search = () => screen.getByRole('combobox', { name: t.productPicker.label });

/** Chờ màn sẵn sàng bán (đã biết ca). */
async function ready() {
  await waitFor(() => expect(screen.getByText(/^Ca mở lúc/)).toBeTruthy());
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  usePosStore.setState(freshPosState());
  useToasts.setState({ items: [] });
  useConnection.getState().reset();
  vi.mocked(native.printReceipt).mockClear();
  vi.mocked(native.openCashDrawer).mockClear();
});
afterEach(() => vi.unstubAllGlobals());

describe('PosPage', () => {
  it('quét mã gọi /sales/lookup và hiện dòng; F2 focus ô tìm; Delete xoá dòng chọn', async () => {
    const { calls } = fakeApi();
    login(OWNER, 100);
    renderPos();
    const user = userEvent.setup();
    await ready();

    scan(COCA);
    expect(await screen.findByText('Coca lon')).toBeTruthy();
    expect(lookups(calls).map((c) => c.path)).toEqual([`/api/v1/sales/lookup?code=${COCA}`]);
    scan(COCA);
    await waitFor(() =>
      expect((screen.getByLabelText(p.line.qtyOf('Coca lon')) as HTMLInputElement).value).toBe('2'),
    );
    expect(screen.getAllByRole('row')).toHaveLength(2); // tiêu đề + 1 dòng

    (document.activeElement as HTMLElement | null)?.blur();
    await user.keyboard('{F2}');
    expect(document.activeElement).toBe(search());

    expect(screen.getAllByRole('row')[1]!.getAttribute('aria-selected')).toBe('true');
    await user.keyboard('{Delete}');
    expect(screen.queryByText('Coca lon')).toBeNull();
    expect(screen.getByText(p.line.empty)).toBeTruthy();
  });

  it('tab còn sau khi unmount/mount lại (localStorage); Ctrl+T tạo tab 2, Ctrl+1 quay lại tab 1', async () => {
    fakeApi();
    login(OWNER, 100);
    const first = renderPos();
    await ready();
    scan(COCA);
    await screen.findByText('Coca lon');
    first.unmount();

    // Khởi động lại ứng dụng: bộ nhớ trong mất, localStorage còn.
    const raw = localStorage.getItem(POS_STORAGE_KEY)!;
    usePosStore.setState(freshPosState());
    localStorage.setItem(POS_STORAGE_KEY, raw);
    await usePosStore.persist.rehydrate();

    renderPos();
    const user = userEvent.setup();
    expect(await screen.findByText('Coca lon')).toBeTruthy();
    await ready();

    await user.keyboard('{Control>}t{/Control}');
    const tab2 = screen.getByRole('tab', { name: p.tabs.name(2) });
    expect(tab2.getAttribute('aria-selected')).toBe('true');
    expect(screen.queryByText('Coca lon')).toBeNull();

    await user.keyboard('{Control>}1{/Control}');
    expect(screen.getByRole('tab', { name: /Hoá đơn 1/ }).getAttribute('aria-selected')).toBe(
      'true',
    );
    expect(screen.getByText('Coca lon')).toBeTruthy();
  });

  it('F9 → Enter gửi POST /invoices với id của tab; thành công đóng tab, gọi printReceipt khi auto_print', async () => {
    const { calls } = fakeApi();
    login(OWNER, 100);
    renderPos();
    const user = userEvent.setup();
    await ready();
    scan(COCA);
    await screen.findByText('Coca lon');
    const tabId = activeTab(usePosStore.getState()).id;

    await user.keyboard('{F9}');
    const dialog = await screen.findByRole('dialog', { name: p.pay.title });
    expect((within(dialog).getByLabelText(p.pay.cash) as HTMLInputElement).value).toBe('10000');
    await user.keyboard('{Enter}');

    await waitFor(() => expect(invoicePosts(calls)).toHaveLength(1));
    expect(invoicePosts(calls)[0]!.body).toEqual({
      id: tabId,
      lines: [{ product_id: 'p1', unit_id: 'u1', qty_milli: 1000 }],
      paid_cash: 10000,
      paid_transfer: 0,
      expected_total: 10000,
    });
    expect(await screen.findByText(p.paid('HD000001'))).toBeTruthy();
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.queryByText('Coca lon')).toBeNull();
    expect(activeTab(usePosStore.getState()).id).not.toBe(tabId);
    expect(usePosStore.getState().tabs).toHaveLength(1);

    await waitFor(() => expect(native.printReceipt).toHaveBeenCalledTimes(1));
    expect(native.printReceipt).toHaveBeenCalledWith({ code: 'HD000001' }, PRINTER, true);
    expect(calls.some((c) => c.path === `/api/v1/invoices/${tabId}/receipt`)).toBe(true);
  });

  it('lỗi mạng khi thanh toán → tab khoá sửa; Thử lại gửi lại đúng id và body cũ', async () => {
    const { calls, state } = fakeApi({ invoice: 'network' });
    login(OWNER, 100);
    renderPos();
    const user = userEvent.setup();
    await ready();
    scan(COCA);
    await screen.findByText('Coca lon');
    const tabId = activeTab(usePosStore.getState()).id;

    await user.keyboard('{F9}');
    await screen.findByRole('dialog', { name: p.pay.title });
    await user.keyboard('{Enter}');

    expect(await screen.findByText(p.unknown.banner)).toBeTruthy();
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(activeTab(usePosStore.getState()).submit).toBe('unknown');
    expect((screen.getByLabelText(p.line.qtyOf('Coca lon')) as HTMLInputElement).disabled).toBe(
      true,
    );
    expect(
      usePosStore.getState().updateLine(activeTab(usePosStore.getState()).lines[0]!.key, {
        qty_milli: 5000,
      }),
    ).toBe(false);
    // Quét thêm khi đang khoá: không tra, không thêm dòng.
    const before = lookups(calls).length;
    scan(COCA);
    expect(lookups(calls)).toHaveLength(before);
    // F9 không mở lại hộp thanh toán.
    await user.keyboard('{F9}');
    expect(screen.queryByRole('dialog')).toBeNull();
    // Khoá còn sau khi tắt mở lại (localStorage).
    expect(localStorage.getItem(POS_STORAGE_KEY)).toContain('"submit":"unknown"');

    state.invoice = 'ok';
    await user.click(screen.getByRole('button', { name: t.common.retry }));
    await waitFor(() => expect(invoicePosts(calls)).toHaveLength(2));
    const [a, b] = invoicePosts(calls);
    expect(b!.body).toEqual(a!.body);
    expect((b!.body as { id: string }).id).toBe(tabId);
    expect(await screen.findByText(p.paid('HD000001'))).toBeTruthy();
    expect(usePosStore.getState().tabs.some((x) => x.id === tabId)).toBe(false);
  });

  it('offline thì F9 không mở thanh toán và nút Thanh toán bị khoá; tab đang soạn vẫn còn', async () => {
    const { calls } = fakeApi();
    login(OWNER, 100);
    renderPos();
    const user = userEvent.setup();
    await ready();
    scan(COCA);
    await screen.findByText('Coca lon');
    const tabId = activeTab(usePosStore.getState()).id;

    // Hộp thanh toán mở trước khi mất kết nối: Enter không gửi gì, tab không thành "chưa rõ".
    await user.keyboard('{F9}');
    const dialog = await screen.findByRole('dialog', { name: p.pay.title });
    act(() => useConnection.getState().setStatus('offline', { reason: 'shutdown', attempt: 1 }));
    expect(within(dialog).getByText(t.connection.writeLocked)).toBeTruthy();
    expect(
      (within(dialog).getByRole('button', { name: p.pay.confirm }) as HTMLButtonElement).disabled,
    ).toBe(true);
    await user.keyboard('{Enter}');
    expect(invoicePosts(calls)).toHaveLength(0);
    expect(activeTab(usePosStore.getState()).submit).toBe('idle');
    await user.click(within(dialog).getByRole('button', { name: t.common.cancel }));

    act(() => useConnection.getState().setStatus('offline', { reason: 'lost', attempt: 1 }));
    expect(screen.getByRole('status').textContent).toContain('Mất kết nối máy chính');
    await user.keyboard('{F9}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(useToasts.getState().items.map((i) => i.message)).toContain(t.connection.writeLocked);
    expect((screen.getByRole('button', { name: p.payButton }) as HTMLButtonElement).disabled).toBe(
      true,
    );
    expect(invoicePosts(calls)).toHaveLength(0);
    expect(activeTab(usePosStore.getState())).toMatchObject({ id: tabId, submit: 'idle' });
    expect(screen.getByText('Coca lon')).toBeTruthy();

    // Nối lại: thanh toán được, đúng một hoá đơn.
    act(() => useConnection.getState().setStatus('online'));
    await user.keyboard('{F9}');
    await screen.findByRole('dialog', { name: p.pay.title });
    await user.keyboard('{Enter}');
    expect(await screen.findByText(p.paid('HD000001'))).toBeTruthy();
    expect(invoicePosts(calls)).toHaveLength(1);
  });

  it('tab unknown, Thử lại khi offline → vẫn khoá, banner chưa rõ kết quả còn', async () => {
    const { calls, state } = fakeApi({ invoice: 'network' });
    login(OWNER, 100);
    renderPos();
    const user = userEvent.setup();
    await ready();
    scan(COCA);
    await screen.findByText('Coca lon');
    const tabId = activeTab(usePosStore.getState()).id;
    await user.keyboard('{F9}');
    await screen.findByRole('dialog', { name: p.pay.title });
    await user.keyboard('{Enter}');
    expect(await screen.findByText(p.unknown.banner)).toBeTruthy();
    expect(invoicePosts(calls)).toHaveLength(1);

    state.invoice = 'ok';
    act(() => useConnection.getState().setStatus('offline', { reason: 'lost', attempt: 1 }));
    await user.click(screen.getByRole('button', { name: t.common.retry }));
    await waitFor(() =>
      expect(useToasts.getState().items.map((i) => i.message)).toContain(p.unknown.offline),
    );
    // Client không gửi gì (OFFLINE), nhưng lần trước chưa rõ nên tab vẫn khoá.
    expect(invoicePosts(calls)).toHaveLength(1);
    expect(activeTab(usePosStore.getState())).toMatchObject({ id: tabId, submit: 'unknown' });
    expect(screen.getByText(p.unknown.banner)).toBeTruthy();

    act(() => useConnection.getState().setStatus('online'));
    await user.click(screen.getByRole('button', { name: t.common.retry }));
    expect(await screen.findByText(p.paid('HD000001'))).toBeTruthy();
    expect(invoicePosts(calls)).toHaveLength(2);
  });

  it('PRICE_CHANGED: tra lại giá, cập nhật dòng và mở khoá; thanh toán lại cùng id với tổng mới', async () => {
    const { calls, state } = fakeApi({ invoice: 'price' });
    login(OWNER, 100);
    renderPos();
    const user = userEvent.setup();
    await ready();
    scan(COCA);
    await screen.findByText('Coca lon');
    const tabId = activeTab(usePosStore.getState()).id;
    // Giá trên máy chính đổi trong lúc hoá đơn chờ.
    state.prices.p1 = 12000;

    await user.keyboard('{F9}');
    await screen.findByRole('dialog', { name: p.pay.title });
    await user.keyboard('{Enter}');

    expect(await screen.findByText(p.priceChangedLine('10.000đ', '12.000đ'))).toBeTruthy();
    expect(useToasts.getState().items.map((i) => i.message)).toContain(p.priceChanged);
    expect(lookups(calls).at(-1)!.path).toBe('/api/v1/sales/lookup?product_id=p1&unit_id=u1');
    const tab = activeTab(usePosStore.getState());
    expect(tab).toMatchObject({ id: tabId, submit: 'idle' });
    expect(tab.lines[0]).toMatchObject({ list_price: 12000, unit_price: 12000 });
    expect(screen.queryByRole('dialog')).toBeNull();

    await user.keyboard('{F9}');
    const dialog = await screen.findByRole('dialog', { name: p.pay.title });
    expect((within(dialog).getByLabelText(p.pay.cash) as HTMLInputElement).value).toBe('12000');
    await user.keyboard('{Enter}');
    await waitFor(() => expect(invoicePosts(calls)).toHaveLength(2));
    const [first, second] = invoicePosts(calls);
    expect(first!.body).toMatchObject({ id: tabId, expected_total: 10000 });
    expect(second!.body).toMatchObject({ id: tabId, expected_total: 12000, paid_cash: 12000 });
    expect(await screen.findByText(p.paid('HD000001'))).toBeTruthy();
  });

  it('tab chưa rõ kết quả: Thử lại bị 403 vẫn khoá; "Bỏ hoá đơn này" chỉ khi có sale.cancel và phải xác nhận', async () => {
    const { calls, state } = fakeApi({ invoice: 'network' });
    login(OWNER, 100);
    renderPos();
    const user = userEvent.setup();
    await ready();
    scan(COCA);
    await screen.findByText('Coca lon');
    const tabId = activeTab(usePosStore.getState()).id;
    await user.keyboard('{F9}');
    await screen.findByRole('dialog', { name: p.pay.title });
    await user.keyboard('{Enter}');
    expect(await screen.findByText(p.unknown.banner)).toBeTruthy();
    expect(screen.queryByRole('button', { name: p.unknown.discard })).toBeNull();

    // Đổi sang người không được bán: máy chính từ chối trước khi xét id → vẫn khoá.
    state.invoice = 'forbidden';
    await user.click(screen.getByRole('button', { name: t.common.retry }));
    await waitFor(() => expect(invoicePosts(calls)).toHaveLength(2));
    await waitFor(() =>
      expect(useToasts.getState().items.map((i) => i.message)).toContain(p.unknown.noPermission),
    );
    expect(activeTab(usePosStore.getState())).toMatchObject({ id: tabId, submit: 'unknown' });
    expect(screen.getByText(p.unknown.banner)).toBeTruthy();
    expect(usePosStore.getState().addLookup(hitOf())).toBeNull();

    // Người có sale.cancel mới thấy nút bỏ; huỷ xác nhận thì tab còn nguyên.
    useSession.setState({ permissions: [...OWNER, 'sale.cancel'] });
    await user.click(await screen.findByRole('button', { name: p.unknown.discard }));
    let confirm = await screen.findByRole('alertdialog', { name: p.unknown.discardTitle });
    expect(within(confirm).getByText(p.unknown.discardBody)).toBeTruthy();
    await user.click(within(confirm).getByRole('button', { name: t.common.cancel }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(usePosStore.getState().tabs.some((x) => x.id === tabId)).toBe(true);

    await user.click(screen.getByRole('button', { name: p.unknown.discard }));
    confirm = await screen.findByRole('alertdialog', { name: p.unknown.discardTitle });
    await user.click(within(confirm).getByRole('button', { name: p.unknown.discardConfirm }));
    await waitFor(() =>
      expect(usePosStore.getState().tabs.some((x) => x.id === tabId)).toBe(false),
    );
    expect(useToasts.getState().items.map((i) => i.message)).toContain(p.unknown.discarded);
    expect(invoicePosts(calls)).toHaveLength(2);
  });

  it('STOCK_INSUFFICIENT tô đỏ đúng dòng và hiện tồn còn lại', async () => {
    fakeApi({ invoice: 'stock' });
    login(OWNER, 100);
    renderPos();
    const user = userEvent.setup();
    await ready();
    scan(COCA);
    await screen.findByText('Coca lon');
    scan(MILK);
    await screen.findByText('Sữa tươi');

    await user.keyboard('{F9}');
    await screen.findByRole('dialog', { name: p.pay.title });
    await user.keyboard('{Enter}');

    const msg = await screen.findByText(p.stockShort('3 hộp'));
    const row = msg.closest('tr')!;
    expect(within(row).getByText('Sữa tươi')).toBeTruthy();
    expect(row.className).toContain('bg-red-50');
    const cocaRow = screen.getByText('Coca lon').closest('tr')!;
    expect(within(cocaRow).queryByRole('alert')).toBeNull();
    // Tab mở khoá để sửa.
    expect(activeTab(usePosStore.getState()).submit).toBe('idle');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('thu ngân (discountMaxPct 10) nhập giảm 11% bị chặn trên ô; ô đơn giá khoá khi thiếu product.edit_price', async () => {
    const { calls } = fakeApi();
    login(CASHIER, 10);
    renderPos();
    const user = userEvent.setup();
    await ready();
    scan(COCA);
    await screen.findByText('Coca lon');

    expect((screen.getByLabelText(p.line.priceOf('Coca lon')) as HTMLInputElement).disabled).toBe(
      true,
    );
    const cell = screen.getByLabelText(p.line.discountOf('Coca lon'));
    await user.click(cell);
    await user.keyboard('11%');
    const row = cell.closest('tr')!;
    expect(within(row).getByRole('alert').textContent).toBe(p.discountCap(10));
    expect(cell.getAttribute('aria-invalid')).toBe('true');

    await user.keyboard('{F9}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(await screen.findByText(p.fixErrors)).toBeTruthy();
    expect(invoicePosts(calls)).toHaveLength(0);

    // 10% thì được.
    await user.clear(cell);
    await user.keyboard('10%');
    expect(within(row).queryByRole('alert')).toBeNull();
  });

  it('có tiền nợ: nút xác nhận disabled khi chưa chọn khách hoặc thiếu sale.customer_debt', async () => {
    fakeApi();
    login(OWNER, 100);
    renderPos();
    const user = userEvent.setup();
    await ready();
    scan(COCA);
    await screen.findByText('Coca lon');

    await user.keyboard('{F9}');
    let dialog = await screen.findByRole('dialog', { name: p.pay.title });
    await user.clear(within(dialog).getByLabelText(p.pay.cash));
    const confirm = () => within(dialog).getByRole('button', { name: p.pay.confirm });
    expect(within(dialog).getByText(p.pay.debtNeedsCustomer)).toBeTruthy();
    expect((confirm() as HTMLButtonElement).disabled).toBe(true);
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    // F3 → gõ số điện thoại → Enter chọn khách.
    await user.keyboard('{F3}');
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole('combobox', { name: p.customer.search }),
      ),
    );
    await user.keyboard('090');
    await screen.findByRole('option', { name: /Chị Lan/ });
    await user.keyboard('{Enter}');
    expect(await screen.findByText('Chị Lan')).toBeTruthy();

    await user.keyboard('{F9}');
    dialog = await screen.findByRole('dialog', { name: p.pay.title });
    await user.clear(within(dialog).getByLabelText(p.pay.cash));
    expect((confirm() as HTMLButtonElement).disabled).toBe(false);

    useSession.setState({ permissions: OWNER.filter((x) => x !== 'sale.customer_debt') });
    await waitFor(() => expect((confirm() as HTMLButtonElement).disabled).toBe(true));
    expect(within(dialog).getByText(p.pay.debtNoPermission)).toBeTruthy();
  });

  it('chưa có ca: hiện hộp mở ca, mở xong mới cho quét', async () => {
    const { calls } = fakeApi({ shift: null });
    login(CASHIER, 10);
    renderPos();
    const user = userEvent.setup();
    const dialog = await screen.findByRole('dialog', { name: p.openShift.title });

    scan(COCA);
    expect(lookups(calls)).toHaveLength(0);

    await user.type(within(dialog).getByLabelText(p.openShift.openingCash), '500000');
    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls.find((c) => c.method === 'POST' && c.path === '/api/v1/shifts')?.body).toEqual({
      opening_cash: 500000,
      note: null,
    });

    scan(COCA);
    expect(await screen.findByText('Coca lon')).toBeTruthy();
  });

  it('thêm nhanh khách (partner.edit): điền sẵn SĐT vừa gõ, lưu xong chọn khách cho hoá đơn', async () => {
    const { calls } = fakeApi();
    login(CASHIER, 10);
    const view = renderPos();
    await ready();
    expect(screen.queryByRole('button', { name: p.customer.add })).toBeNull();
    view.unmount();

    login([...CASHIER, 'partner.edit'], 10);
    renderPos();
    const user = userEvent.setup();
    await ready();
    await user.type(screen.getByRole('combobox', { name: p.customer.search }), '0912345678');
    await user.click(screen.getByRole('button', { name: p.customer.add }));
    const drawer = await screen.findByRole('dialog', { name: t.customers.newTitle });
    const c = t.customers;
    expect((within(drawer).getByRole('textbox', { name: c.phone }) as HTMLInputElement).value).toBe(
      '0912345678',
    );
    await user.type(within(drawer).getByRole('textbox', { name: c.name }), 'Anh Tuấn');
    await user.click(within(drawer).getByRole('button', { name: t.common.save }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(activeTab(usePosStore.getState()).customer).toMatchObject({
      id: 'c9',
      name: 'Anh Tuấn',
    });
    expect(
      calls.find((x) => x.method === 'POST' && x.path === '/api/v1/customers')?.body,
    ).toMatchObject({ name: 'Anh Tuấn', phone: '0912345678' });
  });
});
