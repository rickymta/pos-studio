import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import * as native from '@/lib/native';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { InvoiceDetailPage } from './InvoiceDetailPage';
import { InvoiceListPage } from './InvoiceListPage';
import { todayLocal } from './returnModel';
import type { Invoice } from './returnModel';
import { invoice, json } from './sales.fixtures';

vi.mock('@/lib/native', async (importOriginal) => {
  const orig = await importOriginal<typeof native>();
  return {
    ...orig,
    canPrint: vi.fn(() => true),
    printReceipt: vi.fn(() => Promise.resolve()),
  };
});

const d = t.sales.invoiceDetail;

const PRINTER = {
  kind: 'network',
  address: '192.168.1.50:9100',
  system_name: '',
  paper: 'mm80',
  auto_print: false,
  open_drawer: true,
  copies: 1,
};
const RECEIPT = { code: 'HD000001', total: 30000 };

interface Call {
  method: string;
  path: string;
  query: Record<string, string>;
  body?: unknown;
}

interface FakeOpts {
  inv?: Invoice;
  /** `POST /cancel` bị máy chính từ chối với lý do này (field `status`). */
  cancelReason?: string;
}

function fakeApi(opts: FakeOpts = {}) {
  let inv = opts.inv ?? invoice();
  const calls: Call[] = [];
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
    calls.push({
      method,
      path: url.pathname,
      query: Object.fromEntries(url.searchParams),
      body,
    });
    if (url.pathname === '/api/v1/invoices/i1/cancel' && method === 'POST') {
      if (opts.cancelReason)
        return Promise.resolve(
          json(400, {
            code: 'VALIDATION_FAILED',
            message: `Dữ liệu không hợp lệ (status): ${opts.cancelReason}`,
            details: { field: 'status', reason: opts.cancelReason },
          }),
        );
      inv = {
        ...inv,
        status: 'cancelled',
        cancel_reason: (body as { reason: string }).reason,
        cancelled_at: '2026-11-28T04:00:00.000Z',
      };
      return Promise.resolve(json(200, inv));
    }
    if (url.pathname === '/api/v1/invoices/i1/receipt') return Promise.resolve(json(200, RECEIPT));
    if (url.pathname === '/api/v1/invoices/i1') return Promise.resolve(json(200, inv));
    if (url.pathname === '/api/v1/invoices')
      return Promise.resolve(
        json(200, {
          items: [
            {
              id: 'i1',
              code: 'HD000001',
              created_at: inv.created_at,
              customer_name: 'Chị Lan',
              cashier_name: 'Thu ngân A',
              status: 'completed',
              total: 30000,
              debt_amount: 0,
            },
          ],
          next_cursor: null,
        }),
      );
    if (url.pathname === '/api/v1/sale-returns')
      return Promise.resolve(
        json(200, {
          items:
            inv.active_return_count > 0
              ? [
                  {
                    id: 'r2',
                    code: 'TH000002',
                    created_at: '2026-11-28T03:30:00.000Z',
                    customer_name: 'Chị Lan',
                    invoice_id: 'i1',
                    invoice_code: 'HD000001',
                    line_count: 1,
                    refund_method: 'cash',
                    status: 'completed',
                    total: 10000,
                  },
                ]
              : [],
          next_cursor: null,
        }),
      );
    if (url.pathname === '/api/v1/settings/printer') return Promise.resolve(json(200, PRINTER));
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return calls;
}

function renderAt(path: string, permissions: string[]) {
  useSession.setState({ permissions });
  const router = createMemoryRouter(
    [
      { path: '/invoices', element: <InvoiceListPage /> },
      { path: '/invoices/:id', element: <InvoiceDetailPage /> },
    ],
    { initialEntries: [path] },
  );
  return render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

const cancelPosts = (calls: Call[]) =>
  calls.filter((c) => c.method === 'POST' && c.path.endsWith('/cancel'));

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  vi.mocked(native.canPrint).mockReturnValue(true);
  vi.mocked(native.printReceipt).mockClear();
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(800);
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(1200);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('InvoiceListPage', () => {
  it('mặc định lọc hôm nay, mỗi dòng link tới chi tiết; gõ mã thì tìm mọi ngày', async () => {
    const calls = fakeApi();
    renderAt('/invoices', ['sale.sell']);
    const link = await screen.findByRole('link', { name: /HD000001/ });
    expect(link.getAttribute('href')).toBe('/invoices/i1');
    const first = calls.find((c) => c.path === '/api/v1/invoices')!;
    expect(first.query.from).toBe(todayLocal());
    expect(first.query.to).toBe(todayLocal());

    const user = userEvent.setup();
    await user.type(screen.getByRole('searchbox'), 'HD000001');
    await waitFor(() =>
      expect(calls.filter((c) => c.path === '/api/v1/invoices').at(-1)!.query).toMatchObject({
        q: 'HD000001',
      }),
    );
    expect(calls.filter((c) => c.path === '/api/v1/invoices').at(-1)!.query.from).toBeUndefined();
  });
});

describe('InvoiceDetailPage', () => {
  it('nút Huỷ chỉ hiện với sale.cancel, bắt nhập lý do; lỗi máy chính hiện nguyên văn', async () => {
    fakeApi();
    const view = renderAt('/invoices/i1', ['sale.sell']);
    await screen.findByText(d.title('HD000001'));
    expect(screen.queryByRole('button', { name: d.cancel })).toBeNull();
    view.unmount();

    const reason = 'huỷ phiếu trả TH000002 trước';
    const calls = fakeApi({ cancelReason: reason });
    renderAt('/invoices/i1', ['sale.sell', 'sale.cancel']);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: d.cancel }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: d.cancel }));
    expect(within(dialog).getByRole('alert').textContent).toBe(d.reasonRequired);
    expect(cancelPosts(calls)).toHaveLength(0);

    await user.type(within(dialog).getByRole('textbox', { name: d.reason }), 'Khách đổi ý');
    await user.click(within(dialog).getByRole('button', { name: d.cancel }));
    await waitFor(() => expect(within(dialog).getByRole('alert').textContent).toBe(reason));
    expect(cancelPosts(calls).map((c) => c.body)).toEqual([{ reason: 'Khách đổi ý' }]);
  });

  it('huỷ thành công thì hiện trạng thái đã huỷ và lý do', async () => {
    const calls = fakeApi();
    renderAt('/invoices/i1', ['sale.sell', 'sale.cancel']);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: d.cancel }));
    const dialog = await screen.findByRole('dialog');
    await user.type(within(dialog).getByRole('textbox', { name: d.reason }), 'Nhập nhầm');
    await user.click(within(dialog).getByRole('button', { name: d.cancel }));
    expect(await screen.findByText('Nhập nhầm')).toBeTruthy();
    expect(screen.getByText(t.sales.status.cancelled)).toBeTruthy();
    expect(screen.queryByRole('button', { name: d.cancel })).toBeNull();
    expect(cancelPosts(calls)).toHaveLength(1);
  });

  it('còn phiếu trả chưa huỷ: báo huỷ phiếu trả trước, kèm link, không gửi huỷ', async () => {
    const calls = fakeApi({ inv: invoice({ active_return_count: 1 }) });
    renderAt('/invoices/i1', ['sale.sell', 'sale.cancel']);
    const user = userEvent.setup();
    await screen.findByText(d.title('HD000001'));
    // Chờ danh sách phiếu trả để dialog có link.
    await screen.findByRole('link', { name: 'TH000002' });
    await user.click(screen.getByRole('button', { name: d.cancel }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(d.hasReturns(1))).toBeTruthy();
    expect(within(dialog).getByRole('link', { name: 'TH000002' }).getAttribute('href')).toBe(
      '/sale-returns/r2',
    );
    expect(within(dialog).queryByRole('button', { name: d.cancel })).toBeNull();
    expect(cancelPosts(calls)).toHaveLength(0);
  });

  it('In lại gọi printReceipt với dữ liệu /receipt; ẩn khi không chạy trong Tauri', async () => {
    fakeApi();
    const view = renderAt('/invoices/i1', ['sale.sell']);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: d.reprint }));
    await waitFor(() => expect(native.printReceipt).toHaveBeenCalledTimes(1));
    expect(native.printReceipt).toHaveBeenCalledWith(RECEIPT, PRINTER, false);
    view.unmount();

    vi.mocked(native.canPrint).mockReturnValue(false);
    fakeApi();
    renderAt('/invoices/i1', ['sale.sell']);
    await screen.findByText(d.title('HD000001'));
    expect(screen.queryByRole('button', { name: d.reprint })).toBeNull();
  });

  it('nút Trả hàng (sale.return) sang trang trả hàng của hoá đơn; giá vốn chỉ hiện khi có', async () => {
    fakeApi({ inv: invoice({ lines: [{ ...invoice().lines[0]!, cost_value: 24000 }] }) });
    renderAt('/invoices/i1', ['sale.return']);
    const link = await screen.findByRole('link', { name: d.returnGoods });
    expect(link.getAttribute('href')).toBe('/sale-returns/new?invoice=i1');
    expect(screen.getByText(d.cost)).toBeTruthy();
    expect(screen.getByText('24.000đ')).toBeTruthy();
  });
});
