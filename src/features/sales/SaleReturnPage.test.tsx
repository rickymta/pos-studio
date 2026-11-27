import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { SaleReturnDetailPage } from './SaleReturnDetailPage';
import { SaleReturnPage } from './SaleReturnPage';
import type { Invoice } from './returnModel';
import { invoice, invoiceLine, json } from './sales.fixtures';

const p = t.sales.returnPage;
const rd = t.sales.returnDetail;

const UUID7 = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

interface Call {
  method: string;
  path: string;
  query: Record<string, string>;
  body?: unknown;
}

interface FakeOpts {
  inv?: Invoice;
  /** Hành vi lần lượt của `POST /sale-returns`. */
  posts?: ('network' | 'ok')[];
  /** `POST /sale-returns/r1/cancel` bị từ chối với lý do này. */
  cancelReason?: string;
}

function saleReturn(status: string) {
  return {
    id: 'r1',
    code: 'TH000001',
    status,
    created_at: '2026-11-28T05:00:00.000Z',
    created_by_name: 'Chủ',
    customer_id: 'c1',
    customer_name: 'Chị Lan',
    invoice_id: 'i1',
    invoice_code: 'HD000001',
    note: '',
    refund_method: 'cash',
    refund_cash: 10000,
    refund_transfer: 0,
    refund_debt: 0,
    shift_id: 'sh1',
    total: 10000,
    replayed: false,
    lines: [
      {
        id: 'rl1',
        invoice_line_id: 'l1',
        product_id: 'p1',
        product_name: 'Coca lon',
        unit_name: 'lon',
        qty_milli: 1000,
        base_qty_milli: 1000,
        amount: 10000,
      },
    ],
  };
}

function fakeApi(opts: FakeOpts = {}) {
  const inv = opts.inv ?? invoice();
  const posts = [...(opts.posts ?? ['ok'])];
  const calls: Call[] = [];
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
    calls.push({ method, path: url.pathname, query: Object.fromEntries(url.searchParams), body });
    if (url.pathname === '/api/v1/invoices') {
      const q = url.searchParams.get('q') ?? '';
      const items = inv.code.startsWith(q)
        ? [
            {
              id: inv.id,
              code: inv.code,
              created_at: inv.created_at,
              status: inv.status,
              total: inv.total,
              debt_amount: 0,
            },
          ]
        : [];
      return Promise.resolve(json(200, { items, next_cursor: null }));
    }
    if (url.pathname === `/api/v1/invoices/${inv.id}`) return Promise.resolve(json(200, inv));
    if (url.pathname === '/api/v1/sale-returns' && method === 'POST') {
      const next = posts.shift() ?? 'ok';
      if (next === 'network') return Promise.reject(new TypeError('Failed to fetch'));
      return Promise.resolve(json(201, saleReturn('completed')));
    }
    if (url.pathname === '/api/v1/sale-returns/r1/cancel') {
      if (opts.cancelReason)
        return Promise.resolve(
          json(400, {
            code: 'VALIDATION_FAILED',
            message: `Dữ liệu không hợp lệ (status): ${opts.cancelReason}`,
            details: { field: 'status', reason: opts.cancelReason },
          }),
        );
      return Promise.resolve(json(200, saleReturn('cancelled')));
    }
    if (url.pathname === '/api/v1/sale-returns/r1')
      return Promise.resolve(json(200, saleReturn('completed')));
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return calls;
}

function renderAt(path: string, permissions: string[], withDetail = false) {
  useSession.setState({ permissions });
  const router = createMemoryRouter(
    [
      { path: '/sale-returns/new', element: <SaleReturnPage /> },
      {
        path: '/sale-returns/:id',
        element: withDetail ? <SaleReturnDetailPage /> : <div>chi tiết phiếu trả</div>,
      },
    ],
    { initialEntries: [path] },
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

const returnPosts = (calls: Call[]) =>
  calls.filter((c) => c.method === 'POST' && c.path === '/api/v1/sale-returns');

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useToasts.setState({ items: [] });
});
afterEach(() => vi.unstubAllGlobals());

describe('SaleReturnPage', () => {
  it('quét HD000001 tải hoá đơn; SL vượt còn lại bị chặn; lỗi mạng gửi lại cùng id', async () => {
    const inv = invoice({
      lines: [
        invoiceLine({ returned_qty_milli: 1000, returned_amount: 10000 }),
        invoiceLine({
          id: 'l2',
          product_id: 'p2',
          product_name: 'Sữa tươi',
          sku: 'SP000002',
          unit_name: 'hộp',
          qty_milli: 2000,
          line_total: 60000,
          net_total: 60000,
        }),
      ],
    });
    const calls = fakeApi({ inv, posts: ['network', 'ok'] });
    renderAt('/sale-returns/new', ['sale.return']);
    const user = userEvent.setup();

    scan('HD000001');
    const coca = await screen.findByRole('textbox', { name: p.qtyOf('Coca lon') });
    expect(calls.find((c) => c.path === '/api/v1/invoices')!.query.q).toBe('HD000001');
    // Hoá đơn có khách: được hoàn vào công nợ.
    expect(screen.getByRole('option', { name: t.sales.refundMethod.debt })).toBeTruthy();

    await user.clear(coca);
    await user.type(coca, '3');
    expect(screen.getByText(p.overReturnable('2 lon'))).toBeTruthy();
    expect((screen.getByRole('button', { name: p.submit }) as HTMLButtonElement).disabled).toBe(
      true,
    );

    await user.clear(coca);
    await user.type(coca, '1');
    expect(screen.queryByText(p.overReturnable('2 lon'))).toBeNull();
    // 30.000đ × 1/3 lon.
    expect(screen.getAllByText('10.000đ').length).toBeGreaterThanOrEqual(2);

    await user.click(screen.getByRole('button', { name: p.submit }));
    expect(await screen.findByText(p.unknown)).toBeTruthy();
    expect(
      (screen.getByRole('textbox', { name: p.qtyOf('Coca lon') }) as HTMLInputElement).disabled,
    ).toBe(true);

    await user.click(screen.getByRole('button', { name: t.common.retry }));
    expect(await screen.findByText('chi tiết phiếu trả')).toBeTruthy();
    const bodies = returnPosts(calls).map((c) => c.body as { id: string });
    expect(bodies).toHaveLength(2);
    expect(bodies[0]!.id).toMatch(UUID7);
    expect(bodies[1]).toEqual(bodies[0]);
    expect(bodies[0]).toMatchObject({
      invoice_id: 'i1',
      lines: [{ invoice_line_id: 'l1', qty_milli: 1000 }],
      refund_method: 'cash',
    });
  });

  it('gõ mã tay rồi Enter; hoá đơn không có khách thì không có hoàn vào công nợ', async () => {
    const calls = fakeApi({ inv: invoice({ customer_id: null, customer_name: null }) });
    renderAt('/sale-returns/new', ['sale.return']);
    const user = userEvent.setup();
    const box = screen.getByRole('textbox', { name: p.invoiceCode });

    await user.type(box, 'HD999999{Enter}');
    expect((await screen.findByRole('alert')).textContent).toBe(p.notFound('HD999999'));

    await user.clear(box);
    await user.type(box, 'hd000001{Enter}');
    await screen.findByRole('textbox', { name: p.qtyOf('Coca lon') });
    expect(screen.queryByRole('option', { name: t.sales.refundMethod.debt })).toBeNull();
    expect(screen.getByText(p.debtNeedsCustomer)).toBeTruthy();

    await user.click(screen.getByRole('button', { name: p.returnAll }));
    await user.click(screen.getByRole('button', { name: p.submit }));
    expect(await screen.findByText('chi tiết phiếu trả')).toBeTruthy();
    expect(returnPosts(calls)[0]!.body).toMatchObject({
      lines: [{ invoice_line_id: 'l1', qty_milli: 3000 }],
    });
  });
});

describe('SaleReturnDetailPage', () => {
  it('Huỷ phiếu trả cần sale.cancel; lý do từ chối hiện nguyên văn', async () => {
    fakeApi();
    const view = renderAt('/sale-returns/r1', ['sale.return'], true);
    await screen.findByText(rd.title('TH000001'));
    expect(screen.getByRole('link', { name: 'HD000001' }).getAttribute('href')).toBe(
      '/invoices/i1',
    );
    expect(screen.queryByRole('button', { name: rd.cancel })).toBeNull();
    view.unmount();

    const reason = 'không đủ tồn để huỷ phiếu trả';
    const calls = fakeApi({ cancelReason: reason });
    renderAt('/sale-returns/r1', ['sale.return', 'sale.cancel'], true);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: rd.cancel }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: rd.cancel }));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe(reason));
    expect(calls.filter((c) => c.path === '/api/v1/sale-returns/r1/cancel')).toHaveLength(1);
  });
});
