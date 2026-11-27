import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import type { DeviceMode } from '@/lib/native';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { LAST_USERNAME_KEY, LoginPage } from './LoginPage';

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const LOGIN = {
  session_token: 'sess-1',
  user: { id: 'u1', username: 'thu_kho', display_name: 'Thủ kho', is_owner: false },
  permissions: ['product.view'],
};

function stub() {
  const bodies: unknown[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const path = new URL(String(input)).pathname;
      if (path === '/api/v1/auth/login') {
        bodies.push(JSON.parse(String(init?.body)));
        return Promise.resolve(json(200, LOGIN));
      }
      return Promise.resolve(
        json(200, {
          api_version: '1',
          app_version: '0.1.0',
          setup_required: false,
          store_id: 's1',
          store_name: 'Tạp hoá Mẫu',
        }),
      );
    }),
  );
  return bodies;
}

function mount(mode: DeviceMode) {
  return render(
    <ApiProvider baseUrl="http://10.0.0.5:47615" mode={mode}>
      <LoginPage />
    </ApiProvider>,
  );
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useSession.setState({ deviceToken: 'd1' });
});
afterEach(() => vi.unstubAllGlobals());

describe('LoginPage', () => {
  it('LoginPage: chế độ mobile mở sẵn PIN và điền tên đăng nhập gần nhất', async () => {
    const bodies = stub();
    localStorage.setItem(LAST_USERNAME_KEY, 'thu_kho');
    mount('mobile');
    const username = screen.getByLabelText(t.login.username) as HTMLInputElement;
    expect(username.value).toBe('thu_kho');
    const pin = screen.getByLabelText(t.login.pin) as HTMLInputElement;
    expect(pin.inputMode).toBe('numeric');
    // Đã có tên: con trỏ ở ô PIN.
    expect(document.activeElement).toBe(pin);
    expect(screen.getByRole('button', { name: t.login.usePassword })).toBeTruthy();

    await userEvent.clear(username);
    await userEvent.type(username, 'thu_kho2');
    await userEvent.type(pin, '1234');
    await userEvent.click(screen.getByRole('button', { name: t.login.submit }));
    await waitFor(() => expect(useSession.getState().sessionToken).toBe('sess-1'));
    expect(bodies).toEqual([{ username: 'thu_kho2', pin: '1234' }]);
    expect(localStorage.getItem(LAST_USERNAME_KEY)).toBe('thu_kho2');
  });

  it('máy chính / quầy phụ: mặc định mật khẩu, không điền hay nhớ tên', async () => {
    const bodies = stub();
    localStorage.setItem(LAST_USERNAME_KEY, 'thu_kho');
    mount('counter');
    const username = screen.getByLabelText(t.login.username) as HTMLInputElement;
    expect(username.value).toBe('');
    expect(screen.queryByLabelText(t.login.pin)).toBeNull();
    await userEvent.type(username, 'chu');
    await userEvent.type(screen.getByLabelText(t.login.password), 'mk');
    await userEvent.click(screen.getByRole('button', { name: t.login.submit }));
    await waitFor(() => expect(useSession.getState().sessionToken).toBe('sess-1'));
    expect(bodies).toEqual([{ username: 'chu', password: 'mk' }]);
    expect(localStorage.getItem(LAST_USERNAME_KEY)).toBe('thu_kho');
  });
});
