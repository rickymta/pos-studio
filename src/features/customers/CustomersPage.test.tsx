import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { json } from '@/features/sales/sales.fixtures';
import { ApiProvider } from '@/lib/api/hooks';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { CustomersPage } from './CustomersPage';

const c = t.customers;

const LAN = {
  id: 'c1',
  code: 'KH000001',
  name: 'Chị Lan',
  phone: '0909123456',
  address: 'Q1',
  note: '',
  debt_balance: 150000,
  updated_at: '2026-11-28T01:00:00.000Z',
};

const SHIFT = { id: 'sh1', device_id: 'd1', device_name: 'Quầy 1' };

const V7 = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

interface Call {
  method: string;
  path: string;
  query: Record<string, string>;
  body?: unknown;
}

function fakeApi(opts: { shift?: boolean; payment?: 'ok' | 'network' } = {}) {
  const state = { customer: { ...LAN }, payment: opts.payment ?? 'ok' };
  const calls: Call[] = [];
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
    calls.push({ method, path: url.pathname, query: Object.fromEntries(url.searchParams), body });
    if (url.pathname === '/api/v1/shifts/current')
      return Promise.resolve(json(200, opts.shift ? SHIFT : null));
    if (url.pathname === '/api/v1/customers' && method === 'GET')
      return Promise.resolve(json(200, { items: [state.customer], next_cursor: null }));
    if (url.pathname === '/api/v1/customers' && method === 'POST') {
      const b = body as { name: string; phone: string };
      return Promise.resolve(
        json(201, { ...LAN, id: 'c2', code: 'KH000002', name: b.name, debt_balance: 0 }),
      );
    }
    if (url.pathname === '/api/v1/customers/c1/payments') {
      if (state.payment === 'network') return Promise.reject(new TypeError('Failed to fetch'));
      const amount = (body as { amount: number }).amount;
      state.customer = { ...state.customer, debt_balance: state.customer.debt_balance - amount };
      return Promise.resolve(json(201, { id: 'ce1', code: 'PT000001', amount }));
    }
    if (url.pathname === '/api/v1/customers/c1/debt')
      return Promise.resolve(
        json(200, {
          items: [
            {
              id: 'd1',
              created_at: '2026-11-28T02:00:00.000Z',
              kind: 'sale',
              delta: 150000,
              balance_after: 150000,
              note: '',
              ref_type: 'invoice',
              ref_id: 'i1',
              ref_code: 'HD000001',
            },
          ],
          next_cursor: null,
        }),
      );
    if (url.pathname === '/api/v1/customers/c1' && method === 'DELETE')
      return Promise.resolve(
        json(400, {
          code: 'VALIDATION_FAILED',
          message: 'Dữ liệu không hợp lệ (debt_balance): khách hàng còn công nợ, không xoá được',
          details: { field: 'debt_balance', reason: 'khách hàng còn công nợ, không xoá được' },
        }),
      );
    if (url.pathname === '/api/v1/customers/c1') return Promise.resolve(json(200, state.customer));
    if (url.pathname === '/api/v1/customers/c2')
      return Promise.resolve(json(200, { ...LAN, id: 'c2', code: 'KH000002', name: 'Anh Minh' }));
    if (url.pathname === '/api/v1/invoices')
      return Promise.resolve(json(200, { items: [], next_cursor: null }));
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return Object.assign(calls, { state });
}

function renderAt(path: string, permissions: string[]) {
  useSession.setState({ permissions });
  const router = createMemoryRouter([{ path: '/customers', element: <CustomersPage /> }], {
    initialEntries: [path],
  });
  return render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

const ALL = ['partner.view', 'partner.edit', 'partner.debt', 'cash.shift', 'sale.sell'];
const listCalls = (calls: Call[]) =>
  calls.filter((x) => x.method === 'GET' && x.path === '/api/v1/customers');

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useToasts.setState({ items: [] });
});
afterEach(() => vi.unstubAllGlobals());

describe('CustomersPage', () => {
  it('gõ 0909 gửi q=0909; lọc Đang nợ gửi with_debt_only=true', async () => {
    const calls = fakeApi();
    renderAt('/customers', ['partner.view']);
    await screen.findByText('Chị Lan');
    // Thiếu partner.edit / partner.debt: không có nút thêm, thu nợ.
    expect(screen.queryByRole('button', { name: c.add })).toBeNull();
    expect(screen.queryByRole('button', { name: `${c.collect}: Chị Lan` })).toBeNull();

    const user = userEvent.setup();
    await user.type(screen.getByRole('searchbox'), '0909');
    await waitFor(() => expect(listCalls(calls).at(-1)!.query.q).toBe('0909'));
    await user.click(screen.getByRole('checkbox', { name: c.debtOnly }));
    await waitFor(() => expect(listCalls(calls).at(-1)!.query.with_debt_only).toBe('true'));
  });

  it('Thu nợ gửi POST /customers/{id}/payments với source rồi làm mới công nợ', async () => {
    const calls = fakeApi({ shift: true });
    renderAt('/customers', ALL);
    const user = userEvent.setup();
    expect(await screen.findByText('150.000đ')).toBeTruthy();
    await user.click(screen.getByRole('button', { name: `${c.collect}: Chị Lan` }));
    const dialog = await screen.findByRole('dialog');
    // Quầy đang mở ca: mặc định tiền vào két ca.
    const source = within(dialog).getByRole('combobox', { name: c.source }) as HTMLSelectElement;
    await waitFor(() => expect(source.value).toBe('shift'));
    await user.click(within(dialog).getByRole('button', { name: c.collect }));

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const post = calls.find((x) => x.path === '/api/v1/customers/c1/payments')!;
    expect(post.body).toEqual({
      id: expect.stringMatching(V7),
      amount: 150000,
      method: 'cash',
      source: 'shift',
      note: null,
    });
    expect(await screen.findByText('0đ')).toBeTruthy();
    expect(useToasts.getState().items.map((i) => i.message)).toContain(c.collected('PT000001'));
  });

  it('Thu nợ lỗi mạng: khoá ô, "Thử lại" gửi lại đúng id và số tiền cũ', async () => {
    const calls = fakeApi({ shift: false, payment: 'network' });
    renderAt('/customers', ALL);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: `${c.collect}: Chị Lan` }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: c.collect }));
    expect(await within(dialog).findByText(c.collectUnknown)).toBeTruthy();
    const amount = within(dialog).getByDisplayValue('150.000') as HTMLInputElement;
    expect(amount.disabled).toBe(true);
    const posts = () => calls.filter((x) => x.path === '/api/v1/customers/c1/payments');

    // Mạng thông lại: "Thử lại" gửi đúng body cũ (cùng id).
    calls.state.payment = 'ok';
    await user.click(within(dialog).getByRole('button', { name: t.common.retry }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const [a, b] = posts();
    expect((a!.body as { id: string }).id).toMatch(V7);
    expect(b!.body).toEqual(a!.body);
    expect(a!.body).toMatchObject({ amount: 150000, source: 'store_fund' });
    expect(useToasts.getState().items.map((i) => i.message)).toContain(c.collected('PT000001'));
  });

  it('quầy chưa mở ca: chỉ thu vào quỹ cửa hàng', async () => {
    const calls = fakeApi({ shift: false });
    renderAt('/customers', ALL);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: `${c.collect}: Chị Lan` }));
    const dialog = await screen.findByRole('dialog');
    const source = within(dialog).getByRole('combobox', { name: c.source }) as HTMLSelectElement;
    await waitFor(() => expect(calls.some((x) => x.path === '/api/v1/shifts/current')).toBe(true));
    expect(within(source).queryByRole('option', { name: c.sourceShift })).toBeNull();
    expect(source.value).toBe('store_fund');
  });

  it('xoá khách còn nợ: hiện nguyên văn lý do máy chính', async () => {
    fakeApi();
    renderAt('/customers', ALL);
    const user = userEvent.setup();
    await user.click(
      await screen.findByRole('button', { name: `${t.catalog.common.delete}: Chị Lan` }),
    );
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', {
        name: t.catalog.common.delete,
      }),
    );
    await waitFor(() =>
      expect(useToasts.getState().items.map((i) => i.message)).toContain(
        'khách hàng còn công nợ, không xoá được',
      ),
    );
  });

  it('?id= mở ngăn khách; thẻ Công nợ link tới hoá đơn; tạo khách mới mở ngăn khách đó', async () => {
    const calls = fakeApi();
    renderAt('/customers?id=c1', ALL);
    const user = userEvent.setup();
    const drawer = await screen.findByRole('dialog');
    await within(drawer).findByText(c.details('Chị Lan'));
    await user.click(within(drawer).getByRole('tab', { name: c.tabDebt }));
    const link = await within(drawer).findByRole('link', { name: 'HD000001' });
    expect(link.getAttribute('href')).toBe('/invoices/i1');
    expect(within(drawer).getByText(t.customerDebtKind.sale!)).toBeTruthy();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    await user.click(screen.getByRole('button', { name: c.add }));
    const form = await screen.findByRole('dialog');
    await user.type(within(form).getByRole('textbox', { name: c.name }), 'Anh Minh');
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    expect(await screen.findByText(c.details('Anh Minh'))).toBeTruthy();
    expect(
      calls.find((x) => x.method === 'POST' && x.path === '/api/v1/customers')!.body,
    ).toMatchObject({ name: 'Anh Minh', code: null });
  });
});
