import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { json, loginAsManager, PERMS, ROLES } from './r18.fixtures';
import { RolesPage } from './RolesPage';
import { UsersPage } from './UsersPage';

const USERS = [
  {
    id: 'u-owner',
    username: 'chu',
    display_name: 'Chủ',
    role_id: 'r-owner',
    role_name: 'Chủ cửa hàng',
    active: true,
    has_pin: true,
  },
  {
    id: 'u-mgr',
    username: 'ql',
    display_name: 'Quản lý',
    role_id: 'r-mgr',
    role_name: 'Quản lý ca',
    active: true,
    has_pin: false,
  },
];

interface Calls {
  patches: unknown[];
  posts: unknown[];
}

function setup(ui: React.ReactElement, postUser?: () => Response): Calls {
  const calls: Calls = { patches: [], posts: [] };
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input));
      const method = init?.method ?? 'GET';
      if (method === 'PATCH') calls.patches.push(JSON.parse(String(init?.body)));
      if (method === 'POST') calls.posts.push(JSON.parse(String(init?.body)));
      if (url.pathname === '/api/v1/roles' && method === 'GET')
        return Promise.resolve(json(200, ROLES));
      if (url.pathname === '/api/v1/permissions') return Promise.resolve(json(200, PERMS));
      if (url.pathname === '/api/v1/users' && method === 'GET')
        return Promise.resolve(json(200, USERS));
      if (url.pathname === '/api/v1/users' && method === 'POST' && postUser)
        return Promise.resolve(postUser());
      return Promise.resolve(json(200, ROLES[1]));
    }),
  );
  render(<ApiProvider baseUrl="http://x">{ui}</ApiProvider>);
  return calls;
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useToasts.setState({ items: [] });
  loginAsManager();
});
afterEach(() => vi.unstubAllGlobals());

describe('R18 - RolesPage với người không phải chủ', () => {
  it('không lưu được vai trò có giảm giá 15% khi mức của mình là 10%', async () => {
    const calls = setup(<RolesPage />);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: /Thu ngân/ }));
    const pct = await screen.findByLabelText(t.roles.discountMax);
    await user.clear(pct);
    await user.type(pct, '15');
    await user.click(screen.getByRole('button', { name: t.common.save }));
    expect(await screen.findByText(t.roles.errors.discountCap(10))).toBeTruthy();
    expect(calls.patches).toHaveLength(0);
  });

  it('vô hiệu ô tích của quyền mình không có', async () => {
    setup(<RolesPage />);
    await userEvent.setup().click(await screen.findByRole('button', { name: /Thu ngân/ }));
    const edit = await screen.findByRole('checkbox', { name: 'Thêm, sửa hàng hoá' });
    expect((edit as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByRole('checkbox', { name: 'Bán hàng' }) as HTMLInputElement).disabled).toBe(
      false,
    );
  });

  it('vai trò vượt quyền: chỉ đọc, không có nút Lưu, ô tên bị khoá', async () => {
    setup(<RolesPage />);
    await userEvent.setup().click(await screen.findByRole('button', { name: /Quản lý kho/ }));
    expect(await screen.findByText(t.roles.exceeds)).toBeTruthy();
    expect(screen.queryByRole('button', { name: t.common.save })).toBeNull();
    expect((screen.getByLabelText(t.roles.name) as HTMLInputElement).disabled).toBe(true);
    for (const b of screen.getAllByRole('checkbox')) {
      expect((b as HTMLInputElement).disabled).toBe(true);
    }
  });
});

describe('R18 - UsersPage với người không phải chủ', () => {
  it('ô chọn vai trò ẩn vai trò chủ và vai trò vượt quyền', async () => {
    setup(<UsersPage />);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: t.users.add }));
    const select = await screen.findByLabelText(t.users.role);
    const options = within(select).getAllByRole('option') as HTMLOptionElement[];
    const byName = (n: string) => options.find((o) => o.textContent?.startsWith(n));
    expect(byName('Chủ cửa hàng')).toBeUndefined();
    expect(byName('Quản lý kho')).toBeUndefined();
    expect(byName('Thu ngân')?.disabled).toBe(false);
  });

  it('dòng người dùng thuộc vai trò chủ: sửa, mật khẩu, PIN đều bị vô hiệu', async () => {
    setup(<UsersPage />);
    const dis = async (name: string) =>
      ((await screen.findByRole('button', { name })) as HTMLButtonElement).disabled;
    expect(await dis(`${t.catalog.common.edit}: Chủ`)).toBe(true);
    expect(await dis(`${t.users.resetPassword}: Chủ`)).toBe(true);
    expect(await dis(`${t.users.setPin}: Chủ`)).toBe(true);
    expect(await dis(`${t.users.removePin}: Chủ`)).toBe(true);
    expect(await dis(`${t.users.resetPassword}: Quản lý`)).toBe(false);
  });

  it('lỗi VALIDATION_FAILED của trường không có trong form hiện qua toast', async () => {
    setup(<UsersPage />, () =>
      json(400, {
        code: 'VALIDATION_FAILED',
        message: 'Thông báo chung',
        details: { field: 'role_code', reason: 'Lý do riêng' },
      }),
    );
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: t.users.add }));
    const dialog = await screen.findByRole('dialog');
    await user.type(within(dialog).getByLabelText(t.users.username, { exact: false }), 'thungan2');
    await user.type(
      within(dialog).getByLabelText(t.users.displayName, { exact: false }),
      'Thu Ngân 2',
    );
    await user.selectOptions(within(dialog).getByLabelText(t.users.role), 'r-cashier');
    await user.type(
      within(dialog).getByLabelText(t.users.password, { exact: false }),
      'matkhau456',
    );
    await user.click(within(dialog).getByRole('button', { name: t.common.save }));
    await waitFor(() =>
      expect(useToasts.getState().items.map((i) => i.message)).toContain('Thông báo chung'),
    );
  });
});
