import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { useSession } from '@/stores/session';
import type { LoginOutput } from '@/stores/session';
import { Layout } from './Layout';

function loginOf(name: string, token: string, permissions: string[]): LoginOutput {
  return {
    session_token: token,
    permissions,
    user: {
      id: name,
      username: name,
      display_name: name,
      role_id: 'r',
      role_name: 'r',
      active: true,
      has_pin: false,
    },
  };
}

const A = loginOf('Người A', 'ta', ['product.view', 'system.users']);
const B = loginOf('Người B', 'tb', ['product.view']);

function json(body: unknown) {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { 'Content-Type': 'application/json' },
  });
}

/** Mô phỏng Gate: chỉ hiện Layout khi có phiên. */
function Gate() {
  const has = useSession((s) => s.sessionToken !== undefined);
  const router = createMemoryRouter([{ path: '/', element: <Layout /> }]);
  return has ? <RouterProvider router={router} /> : <div>login</div>;
}

beforeEach(() => useSession.setState(useSession.getInitialState(), true));
afterEach(() => vi.unstubAllGlobals());

describe('Layout', () => {
  it('đăng xuất rồi đăng nhập người khác: me được tải lại, không lộ dữ liệu người trước', async () => {
    const meAuth: string[] = [];
    const f = vi.fn((url: string, init?: RequestInit) => {
      const auth = new Headers(init?.headers).get('Authorization') ?? '';
      if (url.endsWith('/auth/me')) {
        meAuth.push(auth);
        const out = auth === 'Bearer ta' ? A : B;
        return Promise.resolve(json({ user: out.user, permissions: out.permissions }));
      }
      if (url.endsWith('/auth/logout')) return Promise.resolve(new Response(null, { status: 204 }));
      return Promise.resolve(json({ api_version: '1', app_version: 'x', setup_required: false }));
    });
    vi.stubGlobal('fetch', f);

    useSession.getState().setLogin(A);
    render(
      <ApiProvider baseUrl="http://x">
        <Gate />
      </ApiProvider>,
    );
    await screen.findByText('Người A');
    expect(await screen.findByText('Người dùng')).toBeTruthy();
    await waitFor(() => expect(meAuth).toEqual(['Bearer ta']));

    await userEvent.click(screen.getByRole('button', { name: 'Đăng xuất' }));
    await screen.findByText('login');

    useSession.getState().setLogin(B);
    await screen.findByText('Người B');
    await waitFor(() => expect(meAuth).toEqual(['Bearer ta', 'Bearer tb']));
    expect(screen.queryByText('Người A')).toBeNull();
    expect(screen.queryByText('Người dùng')).toBeNull();
  });
});
