import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider, useLocation } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { PurchaseReturnPage } from './PurchaseReturnPage';

const r = t.purchasing.returns;

const milk = {
  id: 'p2',
  sku: 'SP000002',
  name: 'Sữa tươi',
  base_unit: 'hộp',
  track_lot: true,
  units: [
    {
      id: 'u3',
      name: 'hộp',
      factor_milli: 1000,
      sale_price: 35000,
      last_purchase_price: 30000,
      for_sale: true,
      for_purchase: true,
      is_default_sale: true,
      is_default_purchase: true,
      barcodes: [],
      sort: 0,
    },
  ],
};

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function fakeApi() {
  const posts: unknown[] = [];
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    if (method === 'POST' && url.pathname === '/api/v1/purchase-returns') {
      posts.push(JSON.parse(String(init?.body)));
      return Promise.resolve(json(201, { id: 'r1', code: 'TN000001' }));
    }
    if (url.pathname === '/api/v1/suppliers')
      return Promise.resolve(
        json(200, {
          items: [{ id: 's1', code: 'NCC1', name: 'NCC Một', phone: '', address: '', note: '' }],
          next_cursor: null,
        }),
      );
    if (url.pathname === '/api/v1/products')
      return Promise.resolve(
        json(200, {
          items: [
            {
              id: 'p2',
              sku: 'SP000002',
              name: 'Sữa tươi',
              base_unit: 'hộp',
              default_sale_unit_name: 'hộp',
              default_sale_price: 35000,
              primary_image_id: null,
              active: true,
            },
          ],
          next_cursor: null,
        }),
      );
    if (url.pathname === '/api/v1/products/p2') return Promise.resolve(json(200, milk));
    if (url.pathname === '/api/v1/stock/p2/lots')
      return Promise.resolve(
        json(200, [
          {
            lot_id: 'lot1',
            lot_no: 'A1',
            expiry_date: '2027-01-31',
            qty_milli: 5000,
            status: 'ok',
          },
          {
            lot_id: 'lot2',
            lot_no: null,
            expiry_date: '2027-03-01',
            qty_milli: 2000,
            status: 'ok',
          },
        ]),
      );
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return posts;
}

afterEach(() => vi.unstubAllGlobals());

function Where() {
  return <div data-testid="where">{useLocation().pathname}</div>;
}

function renderPage() {
  const router = createMemoryRouter(
    [
      { path: '/purchase-returns/new', element: <PurchaseReturnPage /> },
      { path: '/purchase-returns/:id', element: <Where /> },
    ],
    { initialEntries: ['/purchase-returns/new?supplier=s1'] },
  );
  render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

describe('PurchaseReturnPage', () => {
  it('hàng theo lô phải chọn lô; hoàn tất gửi đúng phiếu trả sau khi xác nhận', async () => {
    useSession.setState({
      permissions: ['purchase.return', 'product.view', 'product.view_cost'],
    });
    const posts = fakeApi();
    renderPage();
    const user = userEvent.setup();
    await user.type(screen.getByRole('combobox', { name: t.productPicker.label }), 'sua');
    await within(await screen.findByRole('listbox')).findByRole('option');
    await user.keyboard('{Enter}');
    const row = (await screen.findByText('Sữa tươi')).closest('tr')!;
    // Giá trả mặc định là giá nhập gần nhất.
    expect(within(row).getByText('30.000đ')).toBeTruthy();

    await user.click(screen.getByRole('button', { name: r.submit }));
    expect((await screen.findByRole('alert')).textContent).toBe(r.errors.lot);
    expect(posts).toHaveLength(0);

    const lot = within(row).getByLabelText(r.lot);
    await waitFor(() => expect(within(lot).getAllByRole('option')).toHaveLength(3));
    await user.selectOptions(lot, 'lot1');
    await user.click(screen.getByRole('radio', { name: t.purchasing.refundMethod.cash }));
    await user.click(screen.getByRole('button', { name: r.submit }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: r.submit }));
    await waitFor(() =>
      expect(posts).toEqual([
        {
          supplier_id: 's1',
          purchase_order_id: null,
          refund_method: 'cash',
          note: '',
          lines: [
            { product_id: 'p2', unit_id: 'u3', lot_id: 'lot1', qty_milli: 1000, unit_price: 30000 },
          ],
        },
      ]),
    );
    // Tạo xong chuyển sang trang chi tiết phiếu trả mới.
    expect((await screen.findByTestId('where')).textContent).toBe('/purchase-returns/r1');
  });

  it('thiếu product.view_cost: ẩn giá, không gửi unit_price để máy chính tự lấy giá', async () => {
    useSession.setState({ permissions: ['purchase.return', 'product.view'] });
    const posts = fakeApi();
    renderPage();
    const user = userEvent.setup();
    await user.type(screen.getByRole('combobox', { name: t.productPicker.label }), 'sua');
    await within(await screen.findByRole('listbox')).findByRole('option');
    await user.keyboard('{Enter}');
    const row = (await screen.findByText('Sữa tươi')).closest('tr')!;
    expect(within(row).queryByLabelText(r.unitPrice)).toBeNull();
    expect(screen.queryByText(r.total)).toBeNull();

    const lot = within(row).getByLabelText(r.lot);
    await waitFor(() => expect(within(lot).getAllByRole('option')).toHaveLength(3));
    await user.selectOptions(lot, 'lot1');
    await user.click(screen.getByRole('button', { name: r.submit }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: r.submit }));
    await waitFor(() => expect(posts).toHaveLength(1));
    expect((posts[0] as { lines: object[] }).lines).toEqual([
      { product_id: 'p2', unit_id: 'u3', lot_id: 'lot1', qty_milli: 1000 },
    ]);
  });
});
