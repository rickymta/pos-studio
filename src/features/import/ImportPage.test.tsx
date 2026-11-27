import { QueryClient } from '@tanstack/react-query';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { ImportPage } from './ImportPage';
import type { ImportCounts, ImportReport } from './importModel';

const s = t.import;

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const zero: ImportCounts = {
  products_created: 0,
  products_updated: 0,
  industries_created: 0,
  categories_created: 0,
  suppliers_created: 0,
  suppliers_updated: 0,
  customers_created: 0,
  customers_updated: 0,
  opening_stock_rows: 0,
  opening_debt_rows: 0,
  opening_customer_debt_rows: 0,
};

const bad: ImportReport = {
  ok: false,
  counts: { ...zero, products_created: 2 },
  errors: [
    { sheet: 'HangHoa', row: 3, column: 'Giá bán', message: 'Giá bán phải là số' },
    { sheet: 'TonDauKy', row: 5, column: 'Hạn dùng', message: 'Ngày không hợp lệ' },
    { sheet: 'HangHoa', row: 7, column: null, message: 'Trùng mã hàng SP01' },
  ],
};

const good: ImportReport = {
  ok: true,
  counts: { ...zero, products_created: 12, suppliers_created: 3, opening_stock_rows: 4 },
  errors: [],
};

interface Call {
  method: string;
  path: string;
  body?: unknown;
}

function fakeApi(preview: ImportReport, commit: ImportReport = preview) {
  const calls: Call[] = [];
  const fn = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    calls.push({ method: init?.method ?? 'GET', path: url.pathname, body: init?.body });
    if (url.pathname === '/api/v1/imports/preview') return Promise.resolve(json(200, preview));
    if (url.pathname === '/api/v1/imports/commit') return Promise.resolve(json(200, commit));
    if (url.pathname === '/api/v1/imports/template.xlsx')
      return Promise.resolve(new Response(new Uint8Array([80, 75]), { status: 200 }));
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', fn);
  return calls;
}

function renderPage(permissions = ['product.import']) {
  useSession.setState({ permissions });
  const router = createMemoryRouter([{ path: '/import', element: <ImportPage /> }], {
    initialEntries: ['/import'],
  });
  return render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

const xlsx = () => new File(['PK'], 'hang.xlsx', { type: 'application/vnd.ms-excel' });

beforeEach(() => useToasts.setState({ items: [] }));
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('ImportPage', () => {
  it('ImportPage: preview có lỗi → hiện bảng lỗi theo sheet/dòng/cột, nút Nhập dữ liệu disabled', async () => {
    const calls = fakeApi(bad);
    renderPage();
    const user = userEvent.setup();
    const commit = screen.getByRole('button', { name: s.commit });
    expect((commit as HTMLButtonElement).disabled).toBe(true);

    await user.upload(screen.getByLabelText(s.chooseFile), xlsx());
    const table = await screen.findByRole('table', { name: s.errors });
    const rows = within(table).getAllByRole('row').slice(1);
    expect(rows).toHaveLength(3);
    expect(within(rows[0]!).getByText('HangHoa')).toBeTruthy();
    expect(within(rows[0]!).getByText('3')).toBeTruthy();
    expect(within(rows[0]!).getByText('Giá bán')).toBeTruthy();
    expect(within(rows[0]!).getByText('Giá bán phải là số')).toBeTruthy();
    expect(within(rows[2]!).getByText('—')).toBeTruthy();
    expect(screen.getByText(s.errorCount(3))).toBeTruthy();
    expect((commit as HTMLButtonElement).disabled).toBe(true);

    const preview = calls.find((c) => c.path === '/api/v1/imports/preview')!;
    expect(preview.method).toBe('POST');
    expect((preview.body as FormData).get('file')).toBeInstanceOf(File);

    await user.selectOptions(screen.getByRole('combobox', { name: s.sheetFilter }), 'TonDauKy');
    const filtered = within(screen.getByRole('table', { name: s.errors }))
      .getAllByRole('row')
      .slice(1);
    expect(filtered).toHaveLength(1);
    expect(within(filtered[0]!).getByText('Ngày không hợp lệ')).toBeTruthy();
    expect(calls.some((c) => c.path === '/api/v1/imports/commit')).toBe(false);
  });

  it('ImportPage: preview ok → commit → toast tóm tắt và invalidate queries', async () => {
    const calls = fakeApi(good);
    const invalidate = vi.spyOn(QueryClient.prototype, 'invalidateQueries');
    renderPage();
    const user = userEvent.setup();
    await user.upload(screen.getByLabelText(s.chooseFile), xlsx());
    expect(await screen.findByText(s.noErrors)).toBeTruthy();
    const summary = screen.getByRole('table', { name: s.summary });
    expect(
      within(summary).getByRole('rowheader', { name: s.counts.products_created }).nextSibling
        ?.textContent,
    ).toBe('12');

    const commit = screen.getByRole('button', { name: s.commit });
    await waitFor(() => expect((commit as HTMLButtonElement).disabled).toBe(false));
    await user.click(commit);

    const expected = s.committed(
      `${s.counts.products_created} 12, ${s.counts.suppliers_created} 3, ${s.counts.opening_stock_rows} 4`,
    );
    await waitFor(() =>
      expect(useToasts.getState().items.map((i) => i.message)).toContain(expected),
    );
    const c = calls.find((x) => x.path === '/api/v1/imports/commit')!;
    expect(c.method).toBe('POST');
    expect((c.body as FormData).get('file')).toBeInstanceOf(File);
    const keys = invalidate.mock.calls.map((a) => (a[0]?.queryKey as unknown[] | undefined)?.[0]);
    expect(keys).toEqual(expect.arrayContaining(['products', 'stock', 'suppliers', 'categories']));
    // Đã nhập xong thì không nhập lại cùng file.
    expect((commit as HTMLButtonElement).disabled).toBe(true);
  });

  it('Tải file mẫu lưu mau-nhap-hang-hoa.xlsx', async () => {
    const calls = fakeApi(good);
    const orig = { create: URL.createObjectURL, revoke: URL.revokeObjectURL };
    URL.createObjectURL = vi.fn(() => 'blob:x');
    URL.revokeObjectURL = vi.fn();
    const saved: string[] = [];
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
      this: HTMLAnchorElement,
    ) {
      saved.push(this.download);
    });
    try {
      renderPage();
      await userEvent.setup().click(screen.getByRole('button', { name: s.template }));
      await waitFor(() => expect(saved).toEqual([s.templateFileName]));
      expect(calls.some((c) => c.path === '/api/v1/imports/template.xlsx')).toBe(true);
    } finally {
      URL.createObjectURL = orig.create;
      URL.revokeObjectURL = orig.revoke;
    }
  });

  it('thiếu product.import thì báo không có quyền', () => {
    fakeApi(good);
    renderPage([]);
    expect(screen.getByText(t.common.noPermission)).toBeTruthy();
  });
});
