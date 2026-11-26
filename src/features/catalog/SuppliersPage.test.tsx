import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { SuppliersPage } from './SuppliersPage';

const s = t.catalog.suppliers;

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const supplier = (debt?: number) => ({
  id: 's1',
  code: 'NCC000001',
  name: 'NCC Một',
  phone: '0901',
  address: 'Hà Nội',
  note: '',
  tax_code: null,
  ...(debt === undefined ? {} : { debt_balance: debt }),
});

interface Call {
  method: string;
  path: string;
  body?: unknown;
}

function fakeApi(opts: { cost: boolean }) {
  const calls: Call[] = [];
  let debt = 500000;
  const fn = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
    calls.push({ method, path: url.pathname, body });
    if (method === 'GET' && url.pathname === '/api/v1/suppliers')
      return Promise.resolve(
        json(200, { items: [supplier(opts.cost ? debt : undefined)], next_cursor: null }),
      );
    if (method === 'POST' && url.pathname === '/api/v1/suppliers/s1/payments') {
      debt -= (body as { amount: number }).amount;
      return Promise.resolve(
        json(201, {
          id: 'c1',
          code: 'PC000001',
          kind: 'payment',
          method: 'cash',
          amount: (body as { amount: number }).amount,
          category: 'supplier_payment',
          entry_date: '2026-11-26',
        }),
      );
    }
    if (url.pathname === '/api/v1/suppliers/s1/debt')
      return Promise.resolve(
        json(200, {
          items: [
            ...(debt < 500000
              ? [
                  {
                    id: 'd2',
                    created_at: '2026-11-26T09:00:00.000Z',
                    kind: 'payment',
                    delta: debt - 500000,
                    balance_after: debt,
                    ref_type: 'cash_entry',
                    ref_id: 'c1',
                    ref_code: 'PC000001',
                    note: '',
                  },
                ]
              : []),
            {
              id: 'd1',
              created_at: '2026-11-25T09:00:00.000Z',
              kind: 'purchase',
              delta: 500000,
              balance_after: 500000,
              ref_type: 'purchase_order',
              ref_id: 'po1',
              ref_code: 'PN000001',
              note: '',
            },
          ],
          next_cursor: null,
        }),
      );
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', fn);
  return calls;
}

function renderPage(permissions: string[]) {
  useSession.setState({ permissions });
  const router = createMemoryRouter([{ path: '/suppliers', element: <SuppliersPage /> }], {
    initialEntries: ['/suppliers'],
  });
  return render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

afterEach(() => vi.unstubAllGlobals());

describe('SuppliersPage', () => {
  it('Trả nợ gửi POST /suppliers/{id}/payments và làm mới công nợ', async () => {
    const calls = fakeApi({ cost: true });
    renderPage(['partner.view', 'partner.debt', 'product.view_cost']);
    const row = (await screen.findByText('NCC Một')).closest('tr')!;
    expect(within(row).getByText('500.000đ')).toBeTruthy();

    const user = userEvent.setup();
    await user.click(within(row).getByRole('button', { name: `${s.pay}: NCC Một` }));
    const dialog = await screen.findByRole('dialog', { name: s.payTitle('NCC Một') });
    // Chưa nhập số tiền thì báo lỗi, không gửi.
    await user.click(within(dialog).getByRole('button', { name: s.pay }));
    expect(within(dialog).getByRole('alert').textContent).toBe(s.amountError);
    await user.type(within(dialog).getByLabelText(s.amount), '200000');
    await user.selectOptions(within(dialog).getByLabelText(s.method), 'transfer');
    await user.click(within(dialog).getByRole('button', { name: s.pay }));

    await waitFor(() =>
      expect(calls.filter((c) => c.method === 'POST').map((c) => c.body)).toEqual([
        { amount: 200000, method: 'transfer', note: null },
      ]),
    );
    await waitFor(() =>
      expect(within(screen.getByText('NCC Một').closest('tr')!).getByText('300.000đ')).toBeTruthy(),
    );
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('ngăn chi tiết có lịch sử nợ, mã chứng từ, số dư sau mỗi bút toán', async () => {
    fakeApi({ cost: true });
    renderPage(['partner.view', 'product.view_cost']);
    await userEvent.setup().click(await screen.findByText('NCC Một'));
    const drawer = await screen.findByRole('dialog', { name: s.details('NCC Một') });
    expect(await within(drawer).findByText('PN000001')).toBeTruthy();
    expect(within(drawer).getByText(t.debtKind.purchase!)).toBeTruthy();
    // Không có partner.debt thì không có nút Trả nợ.
    expect(within(drawer).queryByRole('button', { name: s.pay })).toBeNull();
  });

  it('thiếu product.view_cost: không có cột Công nợ, không gọi lịch sử nợ', async () => {
    const calls = fakeApi({ cost: false });
    renderPage(['partner.view', 'partner.debt']);
    await screen.findByText('NCC Một');
    expect(screen.queryByRole('columnheader', { name: s.debt })).toBeNull();
    await userEvent.setup().click(screen.getByText('NCC Một'));
    const drawer = await screen.findByRole('dialog', { name: s.details('NCC Một') });
    expect(within(drawer).getByText(s.historyNeedsCost)).toBeTruthy();
    expect(within(drawer).getByRole('button', { name: s.pay })).toBeTruthy();
    expect(calls.some((c) => c.path.endsWith('/debt'))).toBe(false);
  });
});
