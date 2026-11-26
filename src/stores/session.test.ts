import type { LoginOutput } from './session';
import { useSession } from './session';

const login: LoginOutput = {
  session_token: 's1',
  permissions: ['product.view', 'product.edit'],
  user: {
    id: 'u1',
    username: 'chu',
    display_name: 'Chủ cửa hàng',
    role_id: 'r1',
    role_name: 'Chủ',
    active: true,
    has_pin: false,
  },
};

beforeEach(() => useSession.setState(useSession.getInitialState(), true));

describe('session store', () => {
  it('clearSession giữ deviceToken', () => {
    const s = useSession.getState();
    s.setDevice('d1');
    s.setLogin(login);
    expect(useSession.getState().sessionToken).toBe('s1');
    useSession.getState().clearSession();
    const after = useSession.getState();
    expect(after.deviceToken).toBe('d1');
    expect(after.sessionToken).toBeUndefined();
    expect(after.user).toBeUndefined();
    expect(after.permissions).toEqual([]);
  });

  it('can() theo permissions', () => {
    useSession.getState().setLogin(login);
    expect(useSession.getState().can('product.view')).toBe(true);
    expect(useSession.getState().can('system.users')).toBe(false);
  });
});
