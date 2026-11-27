import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { formatQty } from '@/lib/format';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { PurchaseReturnDetailPage } from './PurchaseReturnDetailPage';

const d = t.purchasing.returnDetail;

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function detail(withCost: boolean, status: string) {
  const lines: Record<string, unknown>[] = [
    {
      id: 'rl1',
      product_id: 'p1',
      sku: 'SP000001',
      product_name: 'Coca lon',
      unit_id: 'u1',
      unit_name: 'lon',
      lot_id: null,
      lot_no: null,
      expiry_date: null,
      qty_milli: 3000,
      unit_price: 8000,
      line_total: 24000,
    },
    {
      id: 'rl2',
      product_id: 'p2',
      sku: 'SP000002',
      product_name: 'Sữa tươi',
      unit_id: 'u3',
      unit_name: 'hộp',
      lot_id: 'lot1',
      lot_no: 'A1',
      expiry_date: '2027-01-31',
      qty_milli: 1000,
      unit_price: 30000,
      line_total: 30000,
    },
  ];
  const r: Record<string, unknown> = {
    id: 'r1',
    code: 'TN000001',
    status,
    supplier_id: 's1',
    supplier_name: 'NCC Một',
    purchase_order_id: 'o1',
    purchase_order_code: 'PN000003',
    refund_method: 'debt',
    note: 'Hàng lỗi',
    created_at: '2026-11-26T08:00:00.000Z',
    total: 54000,
    lines,
  };
  if (!withCost) {
    delete r.total;
    for (const l of lines) {
      delete l.unit_price;
      delete l.line_total;
    }
  }
  return r;
}

function fakeApi(withCost: boolean) {
  const cancels: string[] = [];
  let status = 'completed';
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    if (method === 'POST' && url.pathname === '/api/v1/purchase-returns/r1/cancel') {
      cancels.push(url.pathname);
      status = 'cancelled';
      return Promise.resolve(json(200, detail(withCost, status)));
    }
    if (url.pathname === '/api/v1/purchase-returns/r1')
      return Promise.resolve(json(200, detail(withCost, status)));
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return cancels;
}

afterEach(() => vi.unstubAllGlobals());

function renderPage() {
  const router = createMemoryRouter(
    [{ path: '/purchase-returns/:id', element: <PurchaseReturnDetailPage /> }],
    { initialEntries: ['/purchase-returns/r1'] },
  );
  render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

describe('PurchaseReturnDetailPage', () => {
  it('hiện đầu phiếu, dòng hàng, giá và link phiếu nhập gốc', async () => {
    useSession.setState({
      permissions: ['purchase.return', 'purchase.create', 'product.view_cost'],
    });
    fakeApi(true);
    renderPage();
    expect(await screen.findByRole('heading', { name: d.title('TN000001') })).toBeTruthy();
    expect(screen.getByText('NCC Một')).toBeTruthy();
    expect(screen.getByText('Hàng lỗi')).toBeTruthy();
    expect(screen.getByText(t.purchasing.refundMethod.debt)).toBeTruthy();
    expect(screen.getByRole('link', { name: 'PN000003' }).getAttribute('href')).toBe(
      '/purchases/o1',
    );

    const coca = screen.getByText('Coca lon').closest('tr')!;
    expect(within(coca).getByText(formatQty(3000, 'lon'))).toBeTruthy();
    expect(within(coca).getByText('8.000đ')).toBeTruthy();
    expect(within(coca).getByText('24.000đ')).toBeTruthy();
    const milk = screen.getByText('Sữa tươi').closest('tr')!;
    expect(within(milk).getByText(d.lotText('A1', '31/01/2027'))).toBeTruthy();
    expect(screen.getByText('54.000đ')).toBeTruthy();
    // Không có `purchase.complete` thì không huỷ được.
    expect(screen.queryByRole('button', { name: d.cancel })).toBeNull();
  });

  it('thiếu product.view_cost: DTO không có giá thì ẩn cột giá và tổng tiền', async () => {
    useSession.setState({ permissions: ['purchase.return'] });
    fakeApi(false);
    renderPage();
    await screen.findByText('Coca lon');
    expect(screen.queryByRole('columnheader', { name: d.unitPrice })).toBeNull();
    expect(screen.queryByRole('columnheader', { name: d.lineTotal })).toBeNull();
    expect(screen.queryByText(d.total)).toBeNull();
    // Không có quyền mở phiếu nhập: mã phiếu nhập chỉ là chữ.
    expect(screen.getByText('PN000003')).toBeTruthy();
    expect(screen.queryByRole('link', { name: 'PN000003' })).toBeNull();
  });

  it('huỷ phiếu trả chỉ gọi máy chính sau khi xác nhận', async () => {
    useSession.setState({ permissions: ['purchase.complete', 'product.view_cost'] });
    const cancels = fakeApi(true);
    renderPage();
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: d.cancel }));
    const dialog = await screen.findByRole('alertdialog');
    expect(within(dialog).getByText(d.cancelConfirm('TN000001'))).toBeTruthy();
    await user.click(within(dialog).getByRole('button', { name: d.keep }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(cancels).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: d.cancel }));
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', { name: d.cancel }),
    );
    await waitFor(() => expect(cancels).toEqual(['/api/v1/purchase-returns/r1/cancel']));
    expect(await screen.findByText(t.purchasing.status.cancelled)).toBeTruthy();
    expect(screen.queryByRole('button', { name: d.cancel })).toBeNull();
  });
});
