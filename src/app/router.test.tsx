import { render, screen, waitFor } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { appRoutes } from './router';

function json(body: unknown) {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { 'Content-Type': 'application/json' },
  });
}

const THU_KHO = ['product.view', 'product.edit', 'purchase.create', 'stocktake.count'];

function login(permissions: string[]) {
  const user = {
    id: 'u1',
    username: 'thu_kho',
    display_name: 'Thủ kho',
    role_id: 'r',
    role_name: 'Thủ kho',
    active: true,
    has_pin: false,
  };
  useSession.getState().setLogin({ session_token: 's1', permissions, user });
  const overview: string[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL) => {
      const path = new URL(String(input)).pathname;
      if (path.endsWith('/auth/me')) return Promise.resolve(json({ user, permissions }));
      if (path.endsWith('/reports/overview')) {
        overview.push(path);
        return Promise.resolve(json({ low_stock: { count: 0, top: [] } }));
      }
      return Promise.resolve(json({ api_version: '1', app_version: 'x', setup_required: false }));
    }),
  );
  return overview;
}

beforeEach(() => useSession.setState(useSession.getInitialState(), true));
afterEach(() => vi.unstubAllGlobals());

describe('router', () => {
  it('"/" chuyển tới /overview; thu_kho cũng vào được /overview', async () => {
    const overview = login(THU_KHO);
    const router = createMemoryRouter(appRoutes, { initialEntries: ['/'] });
    render(
      <ApiProvider baseUrl="http://x">
        <RouterProvider router={router} />
      </ApiProvider>,
    );
    await waitFor(() => expect(router.state.location.pathname).toBe('/overview'));
    expect(await screen.findByRole('heading', { name: t.overview.title })).toBeTruthy();
    expect(await screen.findByText(t.overview.lowStockEmpty)).toBeTruthy();
    expect(overview).toHaveLength(1);
    // Mục "Tổng quan" đứng đầu danh sách, không cần quyền.
    const links = screen.getAllByRole('link').map((a) => a.textContent);
    expect(links[0]).toBe(t.nav.overview);
    expect(links).toContain(t.nav.labels);
    expect(links).not.toContain(t.nav.pos);
  });

  it('người không có quyền nào vẫn có mục Tổng quan', async () => {
    login([]);
    const router = createMemoryRouter(appRoutes, { initialEntries: ['/'] });
    render(
      <ApiProvider baseUrl="http://x">
        <RouterProvider router={router} />
      </ApiProvider>,
    );
    await waitFor(() => expect(router.state.location.pathname).toBe('/overview'));
    expect(screen.getAllByRole('link').map((a) => a.textContent)).toEqual([t.nav.overview]);
  });
});
