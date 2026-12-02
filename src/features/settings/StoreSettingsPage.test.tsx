import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { StoreSettingsPage } from './StoreSettingsPage';

const s = t.storeSettings;

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const ROLES = [
  { id: 'r-owner', name: 'Chủ cửa hàng', is_builtin: true, code: 'owner', permissions: [] },
  { id: 'r-mgr', name: 'Quản lý', is_builtin: false, code: null, permissions: [] },
];

const sampleReport = {
  ok: true,
  counts: {
    products_created: 210,
    products_updated: 0,
    industries_created: 3,
    categories_created: 12,
    suppliers_created: 5,
    suppliers_updated: 0,
    customers_created: 20,
    customers_updated: 0,
    opening_stock_rows: 180,
    opening_debt_rows: 2,
    opening_customer_debt_rows: 4,
  },
  errors: [],
};

interface Call {
  method: string;
  path: string;
  query: Record<string, string>;
  body?: string;
  file?: File;
}

const LOGO =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGP4DwABAQEAG7buVgAAAABJRU5ErkJggg==';

function fakeApi({ hasProducts = false } = {}) {
  const calls: Call[] = [];
  let inventory = { expiry_warning_days: 30, block_expired_sale: true };
  const store = {
    store_id: 's1',
    name: 'Tạp hoá An',
    address: '',
    phone: '',
    logo_png: null as string | null,
  };
  const fn = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? init.body : undefined;
    const file = init?.body instanceof FormData ? (init.body.get('file') as File) : undefined;
    calls.push({
      method,
      path: url.pathname,
      query: Object.fromEntries(url.searchParams),
      body,
      file,
    });
    switch (url.pathname) {
      case '/api/v1/settings/store':
        return Promise.resolve(json(200, store));
      case '/api/v1/store/logo':
        // Máy chính chuẩn hoá ảnh thành PNG xám; ở đây trả ảnh 1×1 cố định.
        store.logo_png = method === 'PUT' ? LOGO : null;
        return Promise.resolve(json(200, store));
      case '/api/v1/settings/inventory':
        if (method === 'PUT') inventory = JSON.parse(body!) as typeof inventory;
        return Promise.resolve(json(200, inventory));
      case '/api/v1/settings/sales':
        return Promise.resolve(
          json(200, {
            allow_sell_beyond_stock: true,
            scale: {
              enabled: true,
              prefixes: ['20'],
              plu_len: 5,
              value_kind: 'weight',
              value_decimals: 3,
            },
            vietqr: null,
            receipt: { footer: '', show_barcode: true, show_transfer_qr: false, show_logo: true },
          }),
        );
      case '/api/v1/settings/printer':
        return Promise.resolve(
          json(200, {
            kind: 'none',
            address: '',
            system_name: '',
            paper: 'mm80',
            copies: 1,
            auto_print: false,
            open_drawer: false,
          }),
        );
      case '/api/v1/roles':
        return Promise.resolve(json(200, ROLES));
      case '/api/v1/products':
        return Promise.resolve(
          json(200, { items: hasProducts ? [{ id: 'p1' }] : [], next_cursor: null }),
        );
      case '/api/v1/imports/sample':
        return Promise.resolve(json(200, sampleReport));
    }
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', fn);
  return calls;
}

const ALL = ['system.settings', 'system.users', 'product.view', 'product.import'];

function renderPage(roleId: string, permissions = ALL) {
  useSession.setState({
    permissions,
    user: {
      id: 'u1',
      username: 'chu',
      display_name: 'Chủ',
      role_id: roleId,
      role_name: '',
      active: true,
      has_pin: false,
    },
  });
  const router = createMemoryRouter([{ path: '/settings', element: <StoreSettingsPage /> }], {
    initialEntries: ['/settings'],
  });
  return render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

beforeEach(() => useToasts.setState({ items: [] }));
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('StoreSettingsPage', () => {
  it('StoreSettingsPage: nút Nạp dữ liệu mẫu disabled khi đã có hàng; chỉ hiện với chủ', async () => {
    const calls = fakeApi({ hasProducts: true });
    renderPage('r-owner');
    expect(await screen.findByText(s.sample.hasProducts)).toBeTruthy();
    const btn = screen.getByRole('button', { name: s.sample.load });
    expect((btn as HTMLButtonElement).disabled).toBe(true);
    expect(calls.find((c) => c.path === '/api/v1/products')?.query.limit).toBe('1');
  });

  it('không phải chủ thì không thấy phần Dữ liệu mẫu', async () => {
    const calls = fakeApi();
    renderPage('r-mgr');
    expect(
      await screen.findByLabelText(s.inventory.expiryWarningDays, { exact: false }),
    ).toBeTruthy();
    // Danh sách vai trò đã về (vai trò r-mgr không phải chủ) thì phần chủ đã được quyết định.
    await waitFor(() => expect(calls.some((c) => c.path === '/api/v1/roles')).toBe(true));
    await screen.findByText(t.storeSettings.inventory.title);
    expect(screen.queryByText(s.sample.title)).toBeNull();
    expect(screen.queryByRole('button', { name: s.sample.load })).toBeNull();
    expect(calls.some((c) => c.path === '/api/v1/products')).toBe(false);
  });

  it('chủ, cửa hàng trống: xác nhận rồi nạp, hiện bảng tóm tắt', async () => {
    const calls = fakeApi();
    renderPage('r-owner');
    const user = userEvent.setup();
    const btn = await screen.findByRole('button', { name: s.sample.load });
    await waitFor(() => expect((btn as HTMLButtonElement).disabled).toBe(false));
    await user.click(btn);
    const dialog = await screen.findByRole('alertdialog');
    expect(calls.some((c) => c.path === '/api/v1/imports/sample')).toBe(false);
    await user.click(within(dialog).getByRole('button', { name: s.sample.confirm }));

    const summary = await screen.findByRole('table', { name: s.sample.result });
    expect(
      within(summary).getByRole('rowheader', { name: t.import.counts.products_created }).nextSibling
        ?.textContent,
    ).toBe('210');
    expect(calls.find((c) => c.path === '/api/v1/imports/sample')?.method).toBe('POST');
    expect(useToasts.getState().items.map((i) => i.message)).toContain(s.sample.loaded);
  });

  it('có phần Bán hàng và Máy in của thiết bị này, đọc từ /settings/sales và /settings/printer', async () => {
    const calls = fakeApi();
    renderPage('r-mgr');
    expect(await screen.findByRole('form', { name: s.sales.title })).toBeTruthy();
    expect(await screen.findByRole('form', { name: s.printer.title })).toBeTruthy();
    expect(calls.some((c) => c.path === '/api/v1/settings/sales')).toBe(true);
    expect(calls.some((c) => c.path === '/api/v1/settings/printer')).toBe(true);
  });

  it('tải logo → xem trước data URL; Xoá logo hỏi xác nhận rồi gọi DELETE', async () => {
    const calls = fakeApi();
    renderPage('r-mgr');
    const user = userEvent.setup();
    const l = s.logo;
    expect(await screen.findByText(l.none)).toBeTruthy();
    expect(screen.queryByRole('button', { name: l.remove })).toBeNull();

    const png = new File([new Uint8Array([0x89, 0x50, 0x4e, 0x47])], 'logo.png', {
      type: 'image/png',
    });
    await user.upload(screen.getByLabelText(l.upload), png);
    const img = await screen.findByRole('img', { name: l.previewAlt });
    expect(img.getAttribute('src')).toBe(`data:image/png;base64,${LOGO}`);
    const put = calls.find((c) => c.path === '/api/v1/store/logo');
    expect(put?.method).toBe('PUT');
    expect(put?.file?.name).toBe('logo.png');
    expect(useToasts.getState().items.map((i) => i.message)).toContain(l.uploaded);
    expect(screen.getByRole('button', { name: l.replace })).toBeTruthy();

    await user.click(screen.getByRole('button', { name: l.remove }));
    const dialog = await screen.findByRole('alertdialog');
    expect(calls.some((c) => c.method === 'DELETE')).toBe(false);
    await user.click(within(dialog).getByRole('button', { name: l.confirm }));
    await screen.findByText(l.none);
    expect(calls.find((c) => c.method === 'DELETE')?.path).toBe('/api/v1/store/logo');
    expect(screen.queryByRole('img', { name: l.previewAlt })).toBeNull();
  });

  it('không có system.settings thì không thấy trang cài đặt', () => {
    const calls = fakeApi();
    renderPage('r-mgr', ['sale.sell']);
    expect(screen.getByText(t.common.noPermission)).toBeTruthy();
    expect(calls).toHaveLength(0);
  });

  it('StoreSettingsPage: ngưỡng hạn dùng ngoài 1..365 báo lỗi trên ô', async () => {
    const calls = fakeApi();
    renderPage('r-mgr');
    const user = userEvent.setup();
    const days = await screen.findByLabelText(s.inventory.expiryWarningDays, { exact: false });
    await waitFor(() => expect((days as HTMLInputElement).value).toBe('30'));
    const form = days.closest('form')!;

    await user.clear(days);
    await user.type(days, '400');
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    expect(within(form).getByRole('alert').textContent).toBe(s.inventory.errors.expiryWarningDays);
    expect(days.className).toContain('border-red-500');
    expect(calls.some((c) => c.method === 'PUT')).toBe(false);

    await user.clear(days);
    await user.type(days, '0');
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    expect(within(form).getByRole('alert')).toBeTruthy();
    expect(calls.some((c) => c.method === 'PUT')).toBe(false);

    await user.clear(days);
    await user.type(days, '45');
    await user.click(within(form).getByRole('checkbox', { name: s.inventory.blockExpiredSale }));
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    await waitFor(() => expect(calls.some((c) => c.method === 'PUT')).toBe(true));
    const put = calls.find((c) => c.method === 'PUT')!;
    expect(put.path).toBe('/api/v1/settings/inventory');
    expect(JSON.parse(put.body!)).toEqual({ expiry_warning_days: 45, block_expired_sale: false });
    expect(within(form).queryByRole('alert')).toBeNull();
  });
});
