import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider, useLocation } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { PurchaseReturnListPage } from './PurchaseReturnListPage';

const l = t.purchasing.returnList;

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const row = (id: string, extra: Record<string, unknown>) => ({
  id,
  code: 'TN000001',
  created_at: '2026-11-26T08:00:00.000Z',
  supplier_id: 's1',
  supplier_name: 'NCC Một',
  purchase_order_code: 'PN000003',
  refund_method: 'debt',
  status: 'completed',
  line_count: 2,
  total: 60000,
  ...extra,
});

function fakeApi(withCost: boolean) {
  const listQueries: URLSearchParams[] = [];
  const f = vi.fn((input: RequestInfo | URL) => {
    const url = new URL(String(input));
    if (url.pathname === '/api/v1/suppliers')
      return Promise.resolve(
        json(200, {
          items: [{ id: 's1', code: 'NCC1', name: 'NCC Một', phone: '', address: '', note: '' }],
          next_cursor: null,
        }),
      );
    if (url.pathname === '/api/v1/purchase-returns') {
      listQueries.push(url.searchParams);
      const items: Record<string, unknown>[] = [
        row('r1', {}),
        row('r2', {
          code: 'TN000002',
          purchase_order_code: null,
          refund_method: 'cash',
          status: 'cancelled',
          line_count: 1,
          total: 15000,
        }),
      ];
      if (!withCost) for (const i of items) delete i.total;
      return Promise.resolve(json(200, { items, next_cursor: null }));
    }
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return listQueries;
}

afterEach(() => vi.unstubAllGlobals());

function Where() {
  return <div data-testid="where">{useLocation().pathname}</div>;
}

function renderPage() {
  const router = createMemoryRouter(
    [
      { path: '/purchase-returns', element: <PurchaseReturnListPage /> },
      { path: '/purchase-returns/new', element: <Where /> },
      { path: '/purchase-returns/:id', element: <Where /> },
    ],
    { initialEntries: ['/purchase-returns'] },
  );
  render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

describe('PurchaseReturnListPage', () => {
  it('liệt kê phiếu trả; bấm dòng mở chi tiết', async () => {
    useSession.setState({ permissions: ['purchase.return', 'product.view_cost'] });
    fakeApi(true);
    renderPage();
    const first = (await screen.findByText('TN000001')).closest('tr')!;
    expect(within(first).getByText('NCC Một')).toBeTruthy();
    expect(within(first).getByText('PN000003')).toBeTruthy();
    expect(within(first).getByText(t.purchasing.refundMethod.debt)).toBeTruthy();
    expect(within(first).getByText(t.purchasing.status.completed)).toBeTruthy();
    expect(within(first).getByText('60.000đ')).toBeTruthy();
    const second = screen.getByText('TN000002').closest('tr')!;
    expect(within(second).getByText(t.purchasing.status.cancelled)).toBeTruthy();
    expect(screen.getByRole('link', { name: l.create }).getAttribute('href')).toBe(
      '/purchase-returns/new',
    );

    await userEvent.setup().click(second);
    expect((await screen.findByTestId('where')).textContent).toBe('/purchase-returns/r2');
  });

  it('lọc theo NCC; thiếu quyền tạo và giá vốn thì ẩn nút tạo và cột tổng tiền', async () => {
    useSession.setState({ permissions: ['purchase.complete'] });
    const queries = fakeApi(false);
    renderPage();
    await screen.findByText('TN000001');
    expect(screen.queryByRole('link', { name: l.create })).toBeNull();
    expect(screen.queryByRole('columnheader', { name: l.total })).toBeNull();

    const supplier = screen.getByRole('combobox', { name: l.supplier });
    await waitFor(() => expect(within(supplier).getAllByRole('option')).toHaveLength(2));
    await userEvent.setup().selectOptions(supplier, 's1');
    await waitFor(() => expect(queries.at(-1)?.get('supplier_id')).toBe('s1'));
  });

  it('không có quyền xem phiếu trả thì báo thiếu quyền', () => {
    useSession.setState({ permissions: ['purchase.create'] });
    fakeApi(true);
    renderPage();
    expect(screen.getByText(t.common.noPermission)).toBeTruthy();
  });
});
