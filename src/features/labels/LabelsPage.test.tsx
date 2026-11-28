import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { LabelsPage } from './LabelsPage';

const l = t.labels;

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const LONG = 'Sữa tươi tiệt trùng có đường Vinamilk hộp 180 ml loại đặc biệt cho cả gia đình';

interface Item {
  unit_id: string;
  product_id: string;
  product_name: string;
  unit_name: string;
  sku: string;
  sale_price: number;
  factor_milli: number;
  barcode: string | null;
  is_weighed: boolean;
  active: boolean;
  for_sale: boolean;
}

function item(p: Partial<Item> & Pick<Item, 'unit_id' | 'product_id'>): Item {
  return {
    product_name: 'Nước suối',
    unit_name: 'chai',
    sku: 'SP000001',
    sale_price: 12000,
    factor_milli: 1000,
    barcode: '8934588012228',
    is_weighed: false,
    active: true,
    for_sale: true,
    ...p,
  };
}

function fakeApi() {
  const items = new Map<string, Item>([
    ['u-chai', item({ unit_id: 'u-chai', product_id: 'p1' })],
    [
      'u-thung',
      item({
        unit_id: 'u-thung',
        product_id: 'p1',
        unit_name: 'thùng',
        sale_price: 270000,
        factor_milli: 24000,
        barcode: null,
      }),
    ],
    [
      'u-sua',
      item({
        unit_id: 'u-sua',
        product_id: 'p2',
        product_name: LONG,
        sku: 'SP000002',
        sale_price: 8500,
        barcode: null,
      }),
    ],
  ]);
  const calls: { method: string; path: string; body: unknown }[] = [];
  const fn = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body: unknown = init?.body ? JSON.parse(String(init.body)) : undefined;
    calls.push({ method, path: url.pathname, body });
    const p = url.pathname;
    if (p === '/api/v1/health') return Promise.resolve(json(200, { store_name: 'Tạp hoá Minh' }));
    if (p === '/api/v1/purchases/po1') {
      return Promise.resolve(
        json(200, {
          id: 'po1',
          code: 'PN000007',
          status: 'completed',
          lines: [
            { unit_id: 'u-thung', product_id: 'p1', qty_milli: 2500 },
            { unit_id: 'u-sua', product_id: 'p2', qty_milli: 12000 },
          ],
        }),
      );
    }
    if (p === '/api/v1/labels/items') {
      const ids = (body as { unit_ids: string[] }).unit_ids;
      return Promise.resolve(
        json(
          200,
          ids.flatMap((id) => items.get(id) ?? []),
        ),
      );
    }
    if (p === '/api/v1/barcodes/internal') {
      const ids = (body as { unit_ids: string[] }).unit_ids;
      const assigned = ids.map((id, i) => {
        const code = `29000000000${i}`.slice(0, 12);
        const barcode =
          code +
          String(
            (10 - ([...code].reduce((s, d, j) => s + Number(d) * (j % 2 ? 3 : 1), 0) % 10)) % 10,
          );
        items.get(id)!.barcode = barcode;
        return { unit_id: id, product_id: items.get(id)!.product_id, barcode };
      });
      return Promise.resolve(json(200, { assigned, skipped: [] }));
    }
    const prod = p.match(/^\/api\/v1\/products\/(p\d)$/);
    if (prod) {
      const units = [...items.values()]
        .filter((i) => i.product_id === prod[1])
        .map((i, k) => ({
          id: i.unit_id,
          name: i.unit_name,
          factor_milli: i.factor_milli,
          sale_price: i.sale_price,
          barcodes: i.barcode ? [i.barcode] : [],
          for_sale: true,
          for_purchase: true,
          is_default_sale: k === 0,
          is_default_purchase: k === 0,
          sort: k,
        }));
      return Promise.resolve(json(200, { id: prod[1], name: 'x', units }));
    }
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', fn);
  return calls;
}

function renderPage(path: string, permissions: string[]) {
  useSession.setState({ permissions });
  const router = createMemoryRouter([{ path: '/labels', element: <LabelsPage /> }], {
    initialEntries: [path],
  });
  return render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

afterEach(() => vi.unstubAllGlobals());

const copiesInputs = () =>
  screen.getAllByRole('spinbutton', { name: l.copies }).map((e) => (e as HTMLInputElement).value);

describe('LabelsPage', () => {
  it('?purchase=id điền dòng theo phiếu, số tem làm tròn lên', async () => {
    fakeApi();
    renderPage('/labels?purchase=po1', ['product.view']);
    expect(await screen.findByText(l.fromPurchase('PN000007'))).toBeTruthy();
    await screen.findByText(LONG);
    // 2,5 thùng → 3 tem; 12 hộp → 12 tem.
    expect(copiesInputs()).toEqual(['3', '12']);
    expect(screen.getByText(l.total(15, 15))).toBeTruthy();
  });

  it('dòng chưa mã: nút tạo mã gọi POST /barcodes/internal rồi hiện mã; không product.edit thì không có nút', async () => {
    const calls = fakeApi();
    const view = renderPage('/labels?purchase=po1', ['product.view', 'product.edit']);
    expect(await screen.findByText(l.missingWarning(2))).toBeTruthy();
    expect(screen.getAllByText(l.noBarcode)).toHaveLength(2);
    await userEvent.click(screen.getByRole('button', { name: l.generate(2) }));
    await waitFor(() => expect(screen.queryByText(l.noBarcode)).toBeNull());
    const post = calls.find((c) => c.path === '/api/v1/barcodes/internal');
    expect(post).toMatchObject({ method: 'POST', body: { unit_ids: ['u-thung', 'u-sua'] } });
    expect(screen.getByText('2900000000018')).toBeTruthy();
    expect(screen.queryByText(l.missingWarning(2))).toBeNull();
    view.unmount();

    fakeApi();
    renderPage('/labels?purchase=po1', ['product.view']);
    expect(await screen.findByText(l.missingWarning(2))).toBeTruthy();
    expect(screen.queryByRole('button', { name: l.generate(2) })).toBeNull();
  });

  it('Xem trước: mỗi tem có một path mã vạch, giá định dạng 12.000đ, tên dài bị cắt', async () => {
    fakeApi();
    renderPage('/labels?unit=u-chai', ['product.view']);
    await screen.findByText('8934588012228');
    const user = userEvent.setup();
    // 3 tem, mẫu 2 tem / hàng → 2 trang.
    await user.selectOptions(screen.getByRole('combobox', { name: l.template }), 'roll-2x35x22');
    fireEvent.change(screen.getByRole('spinbutton', { name: l.copies }), {
      target: { value: '3' },
    });
    await user.click(screen.getByRole('button', { name: l.preview }));
    const preview = screen.getByRole('region', { name: l.preview });
    const pages = preview.querySelectorAll('[data-page]');
    expect(pages).toHaveLength(2);
    const labels = preview.querySelectorAll('[data-label]');
    expect(labels).toHaveLength(3);
    for (const g of labels) {
      expect(g.querySelectorAll('path')).toHaveLength(1);
      expect(g.querySelector('[data-price]')?.textContent).toBe('12.000đ / chai');
    }
    expect(within(preview).getAllByText('8934588012228')).toHaveLength(3);
    // Lựa chọn mẫu được nhớ theo thiết bị.
    expect(JSON.parse(localStorage.getItem('pos.labels.v1')!).template_id).toBe('roll-2x35x22');
  });

  it('tên dài bị cắt bằng … trên tem; dòng chưa mã in không có vạch', async () => {
    fakeApi();
    renderPage('/labels?unit=u-sua', ['product.view']);
    await screen.findByText(LONG);
    await userEvent.click(screen.getByRole('button', { name: l.preview }));
    const g = screen.getByRole('region', { name: l.preview }).querySelector('[data-label]')!;
    const texts = [...g.querySelectorAll('text')].map((e) => e.textContent ?? '');
    expect(texts.some((s) => s.endsWith('…'))).toBe(true);
    expect(texts.join(' ')).not.toContain(LONG);
    expect(g.querySelectorAll('path')).toHaveLength(0);
    expect(g.querySelector('[data-price]')?.textContent).toBe('8.500đ / chai');
  });
});
