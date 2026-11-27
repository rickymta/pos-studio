import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { json } from '@/features/sales/sales.fixtures';
import { ApiProvider } from '@/lib/api/hooks';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { CashBookPage } from './CashBookPage';

const V7 = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

const b = t.cash.book;
const e = t.cash.entryDialog;

const SHIFT = {
  id: 'sh1',
  device_id: 'dev1',
  device_name: 'Quầy 1',
  opened_at: '2026-11-28T01:00:00.000Z',
  opening_cash: 500000,
  handed_to_store_fund: 0,
  note: '',
  totals: {
    cash_receipts: 0,
    cash_payments: 0,
    transfer_receipts: 0,
    transfer_payments: 0,
    expected_cash: 500000,
    invoice_count: 0,
  },
};

const ENTRIES = [
  {
    id: 'ce1',
    code: 'PT000001',
    kind: 'receipt',
    method: 'cash',
    amount: 30000,
    category: 'sale',
    entry_date: '2026-11-28',
    created_at: '2026-11-28T02:00:00.000Z',
    shift_id: 'sh1',
    ref_type: 'invoice',
    ref_id: 'i1',
    ref_code: 'HD000001',
    partner_name: null,
    note: '',
    created_by_name: 'Thu ngân A',
  },
  {
    id: 'ce2',
    code: 'PT000002',
    kind: 'receipt',
    method: 'transfer',
    amount: 100000,
    category: 'customer_payment',
    entry_date: '2026-11-28',
    created_at: '2026-11-28T03:00:00.000Z',
    shift_id: null,
    ref_type: 'customer',
    ref_id: 'c1',
    ref_code: 'KH000001',
    partner_name: 'Chị Lan',
    note: '',
    created_by_name: 'Chủ',
  },
];

interface Call {
  method: string;
  path: string;
  query: Record<string, string>;
  body?: unknown;
}

function fakeApi(opts: { shift?: boolean; entry?: 'ok' | 'network'; storeBalance?: boolean } = {}) {
  const state = { entry: opts.entry ?? 'ok' };
  const calls: Call[] = [];
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
    calls.push({ method, path: url.pathname, query: Object.fromEntries(url.searchParams), body });
    const p = url.pathname;
    if (p === '/api/v1/shifts/current')
      return Promise.resolve(json(200, opts.shift ? SHIFT : null));
    if (p === '/api/v1/shifts')
      return Promise.resolve(json(200, { items: opts.shift ? [SHIFT] : [], next_cursor: null }));
    if (p === '/api/v1/cash-entries' && method === 'POST') {
      if (state.entry === 'network') return Promise.reject(new TypeError('Failed to fetch'));
      return Promise.resolve(json(201, { id: 'ce9', code: 'PC000001', replayed: false }));
    }
    if (p === '/api/v1/cash-entries')
      return Promise.resolve(
        json(200, {
          items: ENTRIES,
          next_cursor: null,
          totals: {
            receipts_cash: 30000,
            payments_cash: 12000,
            receipts_transfer: 100000,
            payments_transfer: 5000,
          },
          // Máy chính bỏ khoá này khi người xem thiếu cash.view_all_shifts.
          ...(opts.storeBalance === false ? {} : { store_fund_cash_balance: 2500000 }),
        }),
      );
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return Object.assign(calls, { state });
}

function renderPage(permissions: string[]) {
  useSession.setState({ permissions });
  const router = createMemoryRouter([{ path: '/cash-book', element: <CashBookPage /> }], {
    initialEntries: ['/cash-book'],
  });
  return render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

const bookCalls = (calls: Call[]) =>
  calls.filter((c) => c.method === 'GET' && c.path === '/api/v1/cash-entries');

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useToasts.setState({ items: [] });
});
afterEach(() => vi.unstubAllGlobals());

describe('CashBookPage', () => {
  it('CashBookPage: chọn Quỹ cửa hàng + tiền mặt gửi fund=store&method=cash; hiện tổng TM và CK tách nhau', async () => {
    const calls = fakeApi();
    renderPage(['cash.view_all_shifts', 'cash.shift']);
    const user = userEvent.setup();
    const totals = await screen.findByTestId('cash-totals');
    expect(bookCalls(calls)[0]!.query).toMatchObject({ fund: 'all' });
    const value = (label: string) => within(totals).getByText(label).nextSibling?.textContent;
    expect(value(b.receiptsCash)).toBe('30.000đ');
    expect(value(b.paymentsCash)).toBe('12.000đ');
    expect(value(b.receiptsTransfer)).toBe('100.000đ');
    expect(value(b.paymentsTransfer)).toBe('5.000đ');
    expect(value(b.storeBalance)).toBe('2.500.000đ');

    await user.selectOptions(screen.getByLabelText(b.fund), 'store');
    await user.selectOptions(screen.getByLabelText(b.method), 'cash');
    await waitFor(() =>
      expect(bookCalls(calls).at(-1)!.query).toMatchObject({ fund: 'store', method: 'cash' }),
    );
    const last = bookCalls(calls).at(-1)!.query;
    expect(last.shift_id).toBeUndefined();
    expect(last.from).toMatch(/^\d{4}-\d{2}-\d{2}$/);

    // Mã chứng từ gốc có link: hoá đơn và khách (thu nợ).
    expect(screen.getByRole('link', { name: 'HD000001' }).getAttribute('href')).toBe(
      '/invoices/i1',
    );
    expect(screen.getByRole('link', { name: 'KH000001' }).getAttribute('href')).toBe(
      '/customers?id=c1',
    );
    // Không có quyền cash.entry thì không có nút lập phiếu.
    expect(screen.queryByRole('button', { name: b.newReceipt })).toBeNull();
  });

  it('CashEntryDialog: có ca mở thì có lựa chọn Két ca này / Quỹ cửa hàng; không ca chỉ có Quỹ cửa hàng', async () => {
    const calls = fakeApi({ shift: true });
    renderPage(['cash.view_all_shifts', 'cash.shift', 'cash.entry']);
    const user = userEvent.setup();
    await screen.findByTestId('cash-totals');
    await user.click(screen.getByRole('button', { name: b.newPayment }));
    const dialog = await screen.findByRole('dialog', { name: e.paymentTitle });
    const source = within(dialog).getByLabelText(e.source) as HTMLSelectElement;
    await waitFor(() =>
      expect([...source.options].map((o) => o.value)).toEqual(['shift', 'store_fund']),
    );
    expect(source.value).toBe('shift');

    // Thiếu số tiền và nội dung thì báo trên ô.
    await user.click(within(dialog).getByRole('button', { name: e.submit }));
    expect(
      within(dialog)
        .getAllByRole('alert')
        .map((a) => a.textContent),
    ).toEqual([e.amountError, e.noteError]);
    await user.type(within(dialog).getByLabelText(e.amount), '45000');
    await user.selectOptions(source, 'store_fund');
    await user.type(within(dialog).getByLabelText(e.note, { exact: false }), 'Mua nước lau nhà');
    await user.click(within(dialog).getByRole('button', { name: e.submit }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === 'POST')?.body).toEqual({
        id: expect.stringMatching(V7),
        kind: 'payment',
        method: 'cash',
        amount: 45000,
        source: 'store_fund',
        note: 'Mua nước lau nhà',
      }),
    );
    expect(useToasts.getState().items.map((i) => i.message)).toContain(e.created('PC000001'));
  });

  it('CashEntryDialog lỗi mạng: khoá ô, "Thử lại" gửi lại đúng phiếu (cùng id)', async () => {
    const calls = fakeApi({ entry: 'network' });
    renderPage(['cash.view_all_shifts', 'cash.shift', 'cash.entry']);
    const user = userEvent.setup();
    await screen.findByTestId('cash-totals');
    await user.click(screen.getByRole('button', { name: b.newReceipt }));
    const dialog = await screen.findByRole('dialog', { name: e.receiptTitle });
    await user.type(within(dialog).getByLabelText(e.amount), '20000');
    await user.type(within(dialog).getByLabelText(e.note, { exact: false }), 'Thu tiền ve chai');
    await user.click(within(dialog).getByRole('button', { name: e.submit }));
    expect(await within(dialog).findByText(e.unknown)).toBeTruthy();
    expect((within(dialog).getByLabelText(e.amount) as HTMLInputElement).disabled).toBe(true);

    calls.state.entry = 'ok';
    await user.click(within(dialog).getByRole('button', { name: t.common.retry }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const posts = calls.filter((c) => c.method === 'POST');
    expect(posts).toHaveLength(2);
    expect(posts[1]!.body).toEqual(posts[0]!.body);
    expect(posts[0]!.body).toMatchObject({ id: expect.stringMatching(V7), amount: 20000 });
  });

  it('quầy chưa mở ca: phiếu chỉ vào Quỹ cửa hàng', async () => {
    fakeApi();
    renderPage(['cash.view_all_shifts', 'cash.shift', 'cash.entry']);
    const user = userEvent.setup();
    await screen.findByTestId('cash-totals');
    await user.click(screen.getByRole('button', { name: b.newReceipt }));
    const dialog = await screen.findByRole('dialog', { name: e.receiptTitle });
    const source = within(dialog).getByLabelText(e.source) as HTMLSelectElement;
    expect([...source.options].map((o) => o.value)).toEqual(['store_fund']);
  });

  it('thiếu cash.view_all_shifts: chỉ xem sổ ca đang mở của quầy này', async () => {
    const calls = fakeApi({ shift: true, storeBalance: false });
    renderPage(['cash.shift', 'cash.entry']);
    const totals = await screen.findByTestId('cash-totals');
    // Không có số dư quỹ cửa hàng.
    expect(within(totals).queryByText(b.storeBalance)).toBeNull();
    expect(bookCalls(calls)[0]!.query).toMatchObject({ fund: 'shift', shift_id: 'sh1' });
    expect(bookCalls(calls)[0]!.query.from).toBeUndefined();
    expect((screen.getByLabelText(b.fund) as HTMLSelectElement).disabled).toBe(true);
    expect(calls.some((c) => c.path === '/api/v1/shifts')).toBe(false);
  });

  it('thiếu cash.view_all_shifts và quầy chưa mở ca: không tải sổ, vẫn lập phiếu được', async () => {
    const calls = fakeApi();
    renderPage(['cash.shift', 'cash.entry']);
    expect(await screen.findByText(b.needShift)).toBeTruthy();
    expect(bookCalls(calls)).toHaveLength(0);
    expect(screen.getByRole('button', { name: b.newReceipt })).toBeTruthy();
  });
});
