import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { ProductListPage } from './ProductListPage';

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const item = (n: number) => ({
  id: `p${n}`,
  sku: `SP${n}`,
  name: `Hàng ${n}`,
  base_unit: 'cái',
  default_sale_unit_name: 'cái',
  default_sale_price: 1000,
  primary_image_id: null,
  active: true,
});

function setup(page2: () => Response) {
  const cursors: (string | null)[] = [];
  const f = vi.fn((input: RequestInfo | URL) => {
    const url = new URL(String(input));
    if (url.pathname === '/api/v1/products') {
      const cursor = url.searchParams.get('cursor');
      cursors.push(cursor);
      return Promise.resolve(
        cursor === null ? json(200, { items: [item(1)], next_cursor: 'c1' }) : page2(),
      );
    }
    return Promise.resolve(json(200, []));
  });
  vi.stubGlobal('fetch', f);
  return cursors;
}

function renderPage() {
  useSession.setState({ permissions: ['product.view'] });
  return render(
    <ApiProvider baseUrl="http://x">
      <ProductListPage />
    </ApiProvider>,
  );
}

afterEach(() => vi.unstubAllGlobals());

describe('ProductListPage tải thêm', () => {
  it('mỗi cursor chỉ gọi một lần khi tải thành công', async () => {
    const cursors = setup(() => json(200, { items: [item(2)], next_cursor: null }));
    renderPage();
    await waitFor(() => expect(cursors).toEqual([null, 'c1']));
    await new Promise((r) => setTimeout(r, 200));
    expect(cursors).toEqual([null, 'c1']);
  });

  it('lỗi tải trang kế: không lặp lại cho tới khi bấm Thử lại', async () => {
    let fail = true;
    const cursors = setup(() =>
      fail
        ? json(400, { code: 'VALIDATION_FAILED', message: 'Lỗi' })
        : json(200, { items: [item(2)], next_cursor: null }),
    );
    renderPage();
    const retry = await screen.findByRole('button', { name: t.common.retry });
    await new Promise((r) => setTimeout(r, 300));
    expect(cursors).toEqual([null, 'c1']);

    fail = false;
    await userEvent.setup().click(retry);
    await waitFor(() => expect(cursors).toEqual([null, 'c1', 'c1']));
    await waitFor(() => expect(screen.queryByRole('button', { name: t.common.retry })).toBeNull());
  });
});
