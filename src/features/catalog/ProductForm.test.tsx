import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { ProductForm } from './ProductForm';

const product = {
  id: 'p1',
  sku: 'SP000001',
  name: 'Coca lon',
  category_id: null,
  brand: 'Coca-Cola',
  base_unit: 'lon',
  track_lot: false,
  is_weighed: false,
  scale_plu: null,
  min_stock_milli: 0,
  description: '',
  active: true,
  primary_image_id: null,
  updated_at: '2026-11-26T08:00:00.000Z',
  images: [],
  units: [
    {
      id: 'u1',
      name: 'lon',
      factor_milli: 1000,
      sale_price: 10000,
      last_purchase_price: 8000,
      for_sale: true,
      for_purchase: true,
      is_default_sale: true,
      is_default_purchase: true,
      barcodes: ['8935049500469'],
      sort: 0,
    },
    {
      id: 'u2',
      name: 'thùng',
      factor_milli: 24000,
      sale_price: 220000,
      last_purchase_price: 190000,
      for_sale: true,
      for_purchase: true,
      is_default_sale: false,
      is_default_purchase: false,
      barcodes: [],
      sort: 1,
    },
  ],
};

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function fakeApi(onPut?: () => Response) {
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    if (url.pathname === '/api/v1/barcodes/internal/next' && method === 'POST')
      return Promise.resolve(json(200, { barcode: '2900000000017' }));
    if (url.pathname === '/api/v1/products/p1' && method === 'GET')
      return Promise.resolve(json(200, product));
    if (url.pathname === '/api/v1/products/p1' && method === 'PUT')
      return Promise.resolve(onPut ? onPut() : json(200, product));
    if (url.pathname === '/api/v1/categories') return Promise.resolve(json(200, []));
    if (url.pathname === '/api/v1/industries') return Promise.resolve(json(200, []));
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return f;
}

function renderForm() {
  return render(
    <ApiProvider baseUrl="http://x">
      <ProductForm productId="p1" onClose={() => {}} onOpenProduct={() => {}} />
    </ApiProvider>,
  );
}

async function openUnitsTab() {
  const user = userEvent.setup();
  await screen.findByDisplayValue('Coca lon');
  await user.click(screen.getByRole('tab', { name: t.catalog.form.tabUnits }));
  return user;
}

afterEach(() => vi.unstubAllGlobals());

describe('ProductForm', () => {
  it('ẩn cột giá nhập khi thiếu product.view_cost', async () => {
    useSession.setState({ permissions: ['product.view', 'product.edit', 'product.edit_price'] });
    fakeApi();
    renderForm();
    await openUnitsTab();
    expect(screen.getByRole('columnheader', { name: t.catalog.units.salePrice })).toBeTruthy();
    expect(screen.queryByRole('columnheader', { name: t.catalog.units.lastPurchase })).toBeNull();
  });

  it('hiện cột giá nhập khi có product.view_cost', async () => {
    useSession.setState({
      permissions: ['product.view', 'product.edit', 'product.edit_price', 'product.view_cost'],
    });
    fakeApi();
    renderForm();
    await openUnitsTab();
    expect(screen.getByRole('columnheader', { name: t.catalog.units.lastPurchase })).toBeTruthy();
  });

  it('khoá giá bán của đơn vị đã có khi thiếu product.edit_price', async () => {
    useSession.setState({ permissions: ['product.view', 'product.edit'] });
    fakeApi();
    renderForm();
    await openUnitsTab();
    const prices = screen.getAllByLabelText(t.catalog.units.salePrice) as HTMLInputElement[];
    expect(prices.map((p) => p.disabled)).toEqual([true, true]);
  });

  it('khoá hệ số của đơn vị bán đã có khi thiếu product.edit_price', async () => {
    useSession.setState({ permissions: ['product.view', 'product.edit'] });
    fakeApi();
    renderForm();
    await openUnitsTab();
    const f = screen.getAllByLabelText(t.catalog.units.factor) as HTMLInputElement[];
    expect(f[1]!.disabled).toBe(true);
  });

  it('mở khoá hệ số khi có product.edit_price', async () => {
    useSession.setState({ permissions: ['product.view', 'product.edit', 'product.edit_price'] });
    fakeApi();
    renderForm();
    await openUnitsTab();
    const f = screen.getAllByLabelText(t.catalog.units.factor) as HTMLInputElement[];
    expect(f[1]!.disabled).toBe(false);
  });

  it('R21: thiếu product.edit_price thì khoá bán/mặc định/xoá; đơn vị mới không bán', async () => {
    useSession.setState({ permissions: ['product.view', 'product.edit'] });
    fakeApi();
    renderForm();
    const user = await openUnitsTab();
    const forSale = () => screen.getAllByRole('checkbox', { name: t.catalog.units.forSale });
    const radios = () => screen.getAllByRole('radio', { name: t.catalog.units.defaultSale });
    const dels = () => screen.getAllByRole('button', { name: t.catalog.units.remove });
    expect(forSale().map((c) => c.hasAttribute('disabled'))).toEqual([true, true]);
    expect(radios().map((c) => c.hasAttribute('disabled'))).toEqual([true, true]);
    expect(dels()[1]!.hasAttribute('disabled')).toBe(true); // đơn vị bán đã có
    await user.click(screen.getByRole('button', { name: t.catalog.units.add }));
    const added = forSale()[2]!;
    expect(added.getAttribute('aria-checked')).toBe('false');
    expect(added.hasAttribute('disabled')).toBe(true);
    expect(dels()[2]!.hasAttribute('disabled')).toBe(false); // đơn vị mới xoá được
  });

  it('R21: có product.edit_price thì mọi điều khiển mở', async () => {
    useSession.setState({ permissions: ['product.view', 'product.edit', 'product.edit_price'] });
    fakeApi();
    renderForm();
    const user = await openUnitsTab();
    await user.click(screen.getByRole('button', { name: t.catalog.units.add }));
    const forSale = screen.getAllByRole('checkbox', { name: t.catalog.units.forSale });
    expect(forSale.map((c) => c.hasAttribute('disabled'))).toEqual([false, false, false]);
    expect(forSale[2]!.getAttribute('aria-checked')).toBe('true');
    const radios = screen.getAllByRole('radio', { name: t.catalog.units.defaultSale });
    expect(radios.map((c) => c.hasAttribute('disabled'))).toEqual([false, false, false]);
    const dels = screen.getAllByRole('button', { name: t.catalog.units.remove });
    expect(dels.map((c) => c.hasAttribute('disabled'))).toEqual([true, false, false]);
    const prices = screen.getAllByLabelText(t.catalog.units.salePrice) as HTMLInputElement[];
    expect(prices.every((p) => !p.disabled)).toBe(true);
  });

  it('Tạo mã nội bộ: điền mã từ /barcodes/internal/next vào đơn vị chưa có mã, chưa lưu tới khi bấm Lưu', async () => {
    useSession.setState({ permissions: ['product.view', 'product.edit', 'product.edit_price'] });
    const f = fakeApi();
    renderForm();
    const user = await openUnitsTab();
    // Chỉ đơn vị chưa có mã (thùng) mới có nút.
    const buttons = screen.getAllByRole('button', { name: t.catalog.units.generateInternal });
    expect(buttons).toHaveLength(1);
    await user.click(buttons[0]!);
    expect(await screen.findByText('2900000000017')).toBeTruthy();
    expect(screen.queryByRole('button', { name: t.catalog.units.generateInternal })).toBeNull();
    const methods = () => f.mock.calls.map(([, init]) => init?.method ?? 'GET');
    expect(methods()).not.toContain('PUT');

    await user.click(screen.getByRole('button', { name: t.common.save }));
    await waitFor(() => expect(methods()).toContain('PUT'));
    const put = f.mock.calls.find(([, init]) => init?.method === 'PUT')!;
    const body = JSON.parse(String(put[1]!.body)) as {
      units: { id?: string; barcodes: string[] }[];
    };
    expect(body.units.find((u) => u.id === 'u2')!.barcodes).toEqual(['2900000000017']);
    expect(body.units.find((u) => u.id === 'u1')!.barcodes).toEqual(['8935049500469']);
  });

  it('ẩn nút Tạo mã nội bộ khi thiếu product.edit', async () => {
    useSession.setState({ permissions: ['product.view'] });
    fakeApi();
    renderForm();
    await openUnitsTab();
    expect(screen.queryByRole('button', { name: t.catalog.units.generateInternal })).toBeNull();
  });

  it("hiện 'Mã đang dùng cho Coca lon' khi server trả DUPLICATE_BARCODE", async () => {
    useSession.setState({ permissions: ['product.view', 'product.edit', 'product.edit_price'] });
    const f = fakeApi(() =>
      json(409, {
        code: 'DUPLICATE_BARCODE',
        message: 'Mã vạch đã tồn tại',
        details: { barcode: '8935049500469', product_id: 'p2', product_name: 'Coca lon' },
      }),
    );
    renderForm();
    const user = await openUnitsTab();
    await user.click(screen.getByRole('button', { name: t.common.save }));
    expect(await screen.findByText(t.catalog.units.duplicateBarcode('Coca lon'))).toBeTruthy();
    expect(f.mock.calls.some(([, init]) => init?.method === 'PUT')).toBe(true);
    await waitFor(() =>
      expect(screen.getByRole('button', { name: t.catalog.units.openProduct })).toBeTruthy(),
    );
  });
});
