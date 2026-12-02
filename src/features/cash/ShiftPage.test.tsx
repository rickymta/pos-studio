import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { json } from '@/features/sales/sales.fixtures';
import { EventsBridge } from '@/lib/api/EventsBridge';
import { ApiProvider } from '@/lib/api/hooks';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { FakeWebSocket } from '@/test/FakeWebSocket';
import type { ShiftSummary } from '@/lib/native';
import type { Shift } from './cashModel';
import { ShiftPage } from './ShiftPage';

const s = t.cash.shift;
const d = t.cash.closeDialog;

function shift(over: Partial<Shift> = {}): Shift {
  return {
    id: 'sh1',
    device_id: 'dev1',
    device_name: 'Quầy 1',
    opened_at: '2026-11-28T01:00:00.000Z',
    opened_by: 'u1',
    opened_by_name: 'Thu ngân A',
    opening_cash: 500000,
    handed_to_store_fund: 0,
    note: '',
    closed_at: null,
    counted_cash: null,
    expected_cash: null,
    diff: null,
    totals: {
      cash_receipts: 200000,
      cash_payments: 50000,
      transfer_receipts: 120000,
      transfer_payments: 0,
      expected_cash: 650000,
      invoice_count: 7,
    },
    ...over,
  };
}

const CLOSED = shift({
  id: 'sh0',
  opened_at: '2026-11-27T01:00:00.000Z',
  closed_at: '2026-11-27T10:00:00.000Z',
  closed_by_name: 'Chủ',
  counted_cash: 640000,
  expected_cash: 650000,
  diff: -10000,
  handed_to_store_fund: 600000,
});

function summary(sh: Shift): ShiftSummary {
  return {
    shift: sh,
    sales: {
      invoice_count: 7,
      gross: 1_250_000,
      discount: 50_000,
      sales: 1_200_000,
      return_count: 1,
      returns: 30_000,
      net: 1_170_000,
    },
    payments: {
      cash: 1_000_000,
      transfer: 120_000,
      debt: 80_000,
      refund_cash: 30_000,
      refund_transfer: 0,
      refund_debt: 0,
    },
    cash_lines: [
      { kind: 'receipt', method: 'cash', category: 'sale', count: 6, amount: 1_000_000 },
      { kind: 'payment', method: 'cash', category: 'other_payment', count: 1, amount: 50_000 },
    ],
    store_name: 'Tạp hoá An',
    store_address: '12 Nguyễn Trãi',
    store_phone: '0909',
  };
}

interface Call {
  method: string;
  path: string;
  query: Record<string, string>;
  body?: unknown;
}

function fakeApi(opts: { current?: Shift | null } = {}) {
  const state = { current: opts.current ?? null };
  const calls: Call[] = [];
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
    calls.push({ method, path: url.pathname, query: Object.fromEntries(url.searchParams), body });
    const p = url.pathname;
    if (p === '/api/v1/shifts/current') return Promise.resolve(json(200, state.current));
    if (p === '/api/v1/shifts' && method === 'POST') {
      // Mô phỏng ca đã bán được một lúc: tiền phải có 650.000đ.
      state.current = shift({ opening_cash: (body as { opening_cash: number }).opening_cash });
      return Promise.resolve(json(201, state.current));
    }
    if (p === '/api/v1/shifts')
      return Promise.resolve(
        json(200, {
          items: [...(state.current ? [state.current] : []), CLOSED],
          next_cursor: null,
        }),
      );
    if (p === '/api/v1/shifts/sh1/close') {
      const b = body as { counted_cash: number; handed_to_store_fund: number };
      const closed = shift({
        closed_at: '2026-11-28T10:00:00.000Z',
        counted_cash: b.counted_cash,
        expected_cash: 650000,
        diff: b.counted_cash - 650000,
        handed_to_store_fund: b.handed_to_store_fund,
      });
      state.current = null;
      return Promise.resolve(json(200, closed));
    }
    if (p === '/api/v1/shifts/sh0') return Promise.resolve(json(200, CLOSED));
    if (p === '/api/v1/shifts/sh0/summary') return Promise.resolve(json(200, summary(CLOSED)));
    if (p === '/api/v1/cash-entries')
      return Promise.resolve(
        json(200, {
          items: [
            {
              id: 'ce1',
              code: 'PT000001',
              kind: 'receipt',
              method: 'cash',
              amount: 30000,
              category: 'sale',
              entry_date: '2026-11-27',
              created_at: '2026-11-27T02:00:00.000Z',
              shift_id: 'sh0',
              ref_type: 'invoice',
              ref_id: 'i1',
              ref_code: 'HD000001',
              note: '',
            },
          ],
          next_cursor: null,
          totals: {
            receipts_cash: 30000,
            payments_cash: 0,
            receipts_transfer: 0,
            payments_transfer: 0,
          },
          store_fund_cash_balance: 0,
        }),
      );
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return calls;
}

function renderAt(path: string, permissions: string[], withEvents = false) {
  useSession.setState({
    permissions,
    ...(withEvents ? { deviceToken: 'd1', sessionToken: 's1' } : {}),
  });
  const router = createMemoryRouter(
    [
      { path: '/shifts', element: <ShiftPage /> },
      { path: '/invoices', element: <div>invoices page</div> },
    ],
    { initialEntries: [path] },
  );
  render(
    <ApiProvider baseUrl="http://x">
      {withEvents && <EventsBridge WebSocketImpl={FakeWebSocket.impl} />}
      <RouterProvider router={router} />
    </ApiProvider>,
  );
  return router;
}

beforeEach(() => {
  FakeWebSocket.reset();
  useSession.setState(useSession.getInitialState(), true);
  useToasts.setState({ items: [] });
});
afterEach(() => vi.unstubAllGlobals());

describe('ShiftPage', () => {
  it('ShiftPage: mở ca gửi opening_cash; hộp chốt ca hiện tiền dự kiến 650.000đ, gõ 640.000 → chênh lệch -10.000đ màu đỏ', async () => {
    const calls = fakeApi();
    renderAt('/shifts', ['cash.shift']);
    const user = userEvent.setup();
    const card = await screen.findByRole('region', { name: s.current });
    await within(card).findByText(s.noShift);
    await user.type(within(card).getByLabelText(s.openingCash), '500000');
    await user.click(within(card).getByRole('button', { name: s.open }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === 'POST' && c.path === '/api/v1/shifts')?.body).toEqual({
        opening_cash: 500000,
        note: null,
      }),
    );

    await user.click(await within(card).findByRole('button', { name: s.close }));
    const dialog = await screen.findByRole('dialog', { name: d.title });
    expect(within(dialog).getByTestId('expected-cash').textContent).toBe('650.000đ');
    await user.type(within(dialog).getByLabelText(d.counted), '640000');
    const diff = within(dialog).getByTestId('cash-diff');
    expect(diff.textContent).toBe('-10.000đ');
    expect(diff.className).toContain('text-red-600');

    // Thừa tiền thì màu xanh.
    await user.clear(within(dialog).getByLabelText(d.counted));
    await user.type(within(dialog).getByLabelText(d.counted), '651000');
    expect(within(dialog).getByTestId('cash-diff').textContent).toBe('+1.000đ');
    expect(within(dialog).getByTestId('cash-diff').className).toContain('text-emerald-600');

    await user.clear(within(dialog).getByLabelText(d.counted));
    await user.type(within(dialog).getByLabelText(d.counted), '640000');
    // Nộp quá tiền đếm được thì báo lỗi, chưa gửi.
    await user.type(within(dialog).getByLabelText(d.handed), '700000');
    await user.click(within(dialog).getByRole('button', { name: d.submit }));
    expect(within(dialog).getByRole('alert').textContent).toBe(d.handedTooMuch);
    expect(calls.some((c) => c.path.endsWith('/close'))).toBe(false);

    await user.clear(within(dialog).getByLabelText(d.handed));
    await user.type(within(dialog).getByLabelText(d.handed), '600000');
    await user.click(within(dialog).getByRole('button', { name: d.submit }));
    await waitFor(() =>
      expect(calls.find((c) => c.path === '/api/v1/shifts/sh1/close')?.body).toEqual({
        counted_cash: 640000,
        handed_to_store_fund: 600000,
        note: null,
      }),
    );
    expect(useToasts.getState().items.map((i) => i.message)).toContain(d.closed('-10.000đ'));
    // Sau khi chốt, thẻ quay lại trạng thái chưa mở ca.
    expect(await within(card).findByText(s.noShift)).toBeTruthy();
  });

  it('hộp chốt ca đang mở: bán thêm (sự kiện) → tiền phải có và chênh lệch cập nhật theo ca mới nhất', async () => {
    fakeApi({ current: shift() });
    renderAt('/shifts', ['cash.shift'], true);
    const user = userEvent.setup();
    const card = await screen.findByRole('region', { name: s.current });
    await user.click(await within(card).findByRole('button', { name: s.close }));
    const dialog = await screen.findByRole('dialog', { name: d.title });
    expect(within(dialog).getByTestId('expected-cash').textContent).toBe('650.000đ');
    await user.type(within(dialog).getByLabelText(d.counted), '700000');
    expect(within(dialog).getByTestId('cash-diff').textContent).toBe('+50.000đ');

    // Quầy bán thêm 50.000đ tiền mặt trong lúc hộp đang mở.
    const sold = shift();
    sold.totals = { ...sold.totals, cash_receipts: 250000, expected_cash: 700000 };
    const base = vi.mocked(fetch).getMockImplementation()!;
    vi.mocked(fetch).mockImplementation((input, init) =>
      new URL(String(input)).pathname === '/api/v1/shifts/current'
        ? Promise.resolve(json(200, sold))
        : base(input, init),
    );
    const ws = FakeWebSocket.last();
    act(() => {
      ws.open();
      ws.receive({ kind: 'ready', device_id: 'd1', seq: 1, server_app_version: '0.1.0' });
      ws.receive({ kind: 'invoice.changed', ids: ['i9'], seq: 2, at: '', truncated: false });
    });
    await waitFor(() =>
      expect(within(dialog).getByTestId('expected-cash').textContent).toBe('700.000đ'),
    );
    expect(within(dialog).getByTestId('cash-diff').textContent).toBe('0đ');
  });

  it('thiếu cash.view_all_shifts: báo chỉ thấy ca của mình; bấm ca mở chi tiết có link hoá đơn của ca', async () => {
    const calls = fakeApi({ current: shift() });
    const router = renderAt('/shifts', ['cash.shift']);
    const user = userEvent.setup();
    const list = await screen.findByRole('region', { name: s.list });
    expect(within(list).getByText(s.ownOnly)).toBeTruthy();
    const row = (await within(list).findAllByText('27/11/2026', { exact: false }))[0]!.closest(
      'tr',
    )!;
    expect(within(row).getByText('-10.000đ').className).toContain('text-red-600');
    await user.click(row);

    const drawer = await screen.findByRole('dialog');
    await within(drawer).findByText('HD000001');
    expect(router.state.location.search).toBe('?id=sh0');
    expect(calls.find((c) => c.path === '/api/v1/cash-entries')?.query).toMatchObject({
      fund: 'shift',
      shift_id: 'sh0',
    });
    expect(within(drawer).getByRole('link', { name: 'HD000001' }).getAttribute('href')).toBe(
      '/invoices/i1',
    );
    // Ca đã chốt: không có nút chốt, có số đếm và chênh lệch.
    expect(within(drawer).queryByRole('button', { name: s.close })).toBeNull();
    await user.click(within(drawer).getByRole('link', { name: s.invoices }));
    await screen.findByText('invoices page');
    expect(router.state.location.search).toBe('?shift_id=sh0');
  });

  it('ngăn kéo ca: In A4 dựng ShiftCloseSheet trong print-root (doanh thu, chênh lệch)', async () => {
    const calls = fakeApi({ current: shift() });
    const print = vi.spyOn(window, 'print').mockImplementation(() => {});
    renderAt('/shifts?id=sh0', ['cash.shift']);
    const user = userEvent.setup();
    const drawer = await screen.findByRole('dialog');
    const group = await within(drawer).findByRole('group', { name: t.cash.print.menu });
    // Trình duyệt: không in nhiệt, chỉ A4 và xem trước.
    expect(within(group).queryByRole('button', { name: t.cash.print.thermalShort })).toBeNull();
    await user.click(within(group).getByRole('button', { name: t.cash.print.a4 }));
    await waitFor(() => expect(print).toHaveBeenCalled());
    expect(calls.some((c) => c.path === '/api/v1/shifts/sh0/summary')).toBe(true);

    const sheet = within(document.getElementById('print-root')!).getByTestId('shift-close-sheet');
    const sh = t.cash.sheet;
    expect(within(sheet).getByText(sh.title)).toBeTruthy();
    expect(within(sheet).queryByTestId('sheet-provisional')).toBeNull();
    expect(within(sheet).getByText('Tạp hoá An')).toBeTruthy();
    const valueOf = (label: string) => within(sheet).getByText(label).nextSibling?.textContent;
    expect(valueOf(sh.net)).toBe('1.170.000đ');
    expect(valueOf(sh.diff)).toBe('-10.000đ');
    expect(valueOf(sh.handed)).toBe('600.000đ');
    expect(valueOf(sh.returns(1))).toBe('-30.000đ');
    expect(
      within(sheet).getByText(`${t.cash.kind.payment} · ${t.cashCategory.other_payment}`),
    ).toBeTruthy();
    print.mockRestore();
  });

  it('không có cash.shift thì không vào được', () => {
    fakeApi();
    renderAt('/shifts', ['sale.sell']);
    expect(screen.getByText(t.common.noPermission)).toBeTruthy();
  });
});
