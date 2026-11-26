import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { RolesPage } from './RolesPage';

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const PERMS = [
  { key: 'product.view', label: 'Xem hàng hoá' },
  { key: 'sale.sell', label: 'Bán hàng' },
  { key: 'sale.discount', label: 'Giảm giá' },
  { key: 'system.users', label: 'Quản lý người dùng, vai trò' },
];

const ROLES = [
  {
    id: 'r-owner',
    name: 'Chủ cửa hàng',
    is_builtin: true,
    code: 'owner',
    permissions: PERMS.map((p) => ({ permission: p.key, value: null })),
  },
  {
    id: 'r-cashier',
    name: 'Thu ngân',
    is_builtin: true,
    code: 'cashier',
    permissions: [{ permission: 'sale.sell', value: null }],
  },
];

function setup() {
  const patches: unknown[] = [];
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    if (url.pathname === '/api/v1/roles' && init?.method === 'GET')
      return Promise.resolve(json(200, ROLES));
    if (url.pathname === '/api/v1/permissions') return Promise.resolve(json(200, PERMS));
    if (url.pathname === '/api/v1/roles/r-cashier' && init?.method === 'PATCH') {
      patches.push(JSON.parse(String(init.body)));
      return Promise.resolve(json(200, ROLES[1]));
    }
    return Promise.resolve(json(200, {}));
  });
  vi.stubGlobal('fetch', f);
  useSession.setState({
    permissions: PERMS.map((p) => p.key),
    user: {
      id: 'u1',
      username: 'chu',
      display_name: 'Chủ',
      role_id: 'r-owner',
      role_name: 'Chủ cửa hàng',
      active: true,
      has_pin: false,
    },
  });
  render(
    <ApiProvider baseUrl="http://x">
      <RolesPage />
    </ApiProvider>,
  );
  return patches;
}

afterEach(() => vi.unstubAllGlobals());

describe('RolesPage', () => {
  it('vai trò owner hiển thị chỉ đọc', async () => {
    setup();
    await userEvent.setup().click(await screen.findByRole('button', { name: /Chủ cửa hàng/ }));
    expect(await screen.findByText(t.roles.readOnly)).toBeTruthy();
    const boxes = screen.getAllByRole('checkbox');
    expect(boxes).toHaveLength(PERMS.length);
    for (const b of boxes) {
      expect((b as HTMLInputElement).disabled).toBe(true);
      expect((b as HTMLInputElement).checked).toBe(true);
    }
    expect(screen.queryByRole('button', { name: t.common.save })).toBeNull();
  });

  it('tích sale.discount hiện ô % tối đa và gửi value khi lưu', async () => {
    const patches = setup();
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: /Thu ngân/ }));
    expect(screen.queryByLabelText(t.roles.discountMax)).toBeNull();

    await user.click(await screen.findByRole('checkbox', { name: 'Giảm giá' }));
    const pct = await screen.findByLabelText(t.roles.discountMax);
    await user.clear(pct);
    await user.type(pct, '15');
    await user.click(screen.getByRole('button', { name: t.common.save }));

    await waitFor(() => expect(patches).toHaveLength(1));
    expect(patches[0]).toMatchObject({
      permissions: expect.arrayContaining([
        { permission: 'sale.sell' },
        { permission: 'sale.discount', value: 15 },
      ]) as unknown,
    });
  });
});
