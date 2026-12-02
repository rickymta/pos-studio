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

  it('markDeviceRevoked xoá token và phiên, bật cờ; setDevice tắt cờ; clearDevice không bật cờ', () => {
    const s = useSession.getState();
    s.setDevice('d1');
    s.setLogin(login);
    useSession.getState().markDeviceRevoked();
    let after = useSession.getState();
    expect(after.deviceToken).toBeUndefined();
    expect(after.sessionToken).toBeUndefined();
    expect(after.permissions).toEqual([]);
    expect(after.deviceRevoked).toBe(true);
    useSession.getState().setDevice('d2');
    expect(useSession.getState().deviceRevoked).toBe(false);
    useSession.getState().setLogin(login);
    useSession.getState().clearDevice();
    after = useSession.getState();
    expect(after.deviceToken).toBeUndefined();
    expect(after.sessionToken).toBeUndefined();
    expect(after.deviceRevoked).toBe(false);
  });

  it('markDeviceRevoked / markDeviceUnknown nhớ tên thiết bị cũ để ghép lại; clearDevice quên', () => {
    useSession.getState().setDevice('d1', 'Quầy 2');
    useSession.getState().markDeviceRevoked();
    expect(useSession.getState().lastDeviceName).toBe('Quầy 2');
    expect(useSession.getState().deviceName).toBeUndefined();
    // Bị thu hồi lần nữa khi chưa biết tên mới: giữ tên đã nhớ.
    useSession.getState().markDeviceRevoked();
    expect(useSession.getState().lastDeviceName).toBe('Quầy 2');

    useSession.getState().setDevice('d2', 'Quầy 3');
    useSession.getState().markDeviceUnknown();
    let s = useSession.getState();
    expect(s.deviceUnknown).toBe(true);
    expect(s.deviceRevoked).toBe(false);
    expect(s.deviceToken).toBeUndefined();
    expect(s.lastDeviceName).toBe('Quầy 3');
    useSession.getState().setDevice('d3');
    expect(useSession.getState().deviceUnknown).toBe(false);
    useSession.getState().clearDevice();
    s = useSession.getState();
    expect(s.lastDeviceName).toBeUndefined();
    expect(s.deviceUnknown).toBe(false);
  });

  it('can() theo permissions', () => {
    useSession.getState().setLogin(login);
    expect(useSession.getState().can('product.view')).toBe(true);
    expect(useSession.getState().can('system.users')).toBe(false);
  });

  it('lưu ở localStorage khoá pos.session, chỉ các trường dữ liệu, và nạp lại được', async () => {
    useSession.getState().setDevice('d1');
    useSession.getState().setLogin(login);
    const raw = JSON.parse(localStorage.getItem('pos.session') ?? 'null') as {
      state: Record<string, unknown>;
    };
    expect(Object.keys(raw.state).sort()).toEqual(
      [
        'deviceRevoked',
        'deviceToken',
        'deviceUnknown',
        'knownEpoch',
        'permissions',
        'sessionToken',
        'user',
      ].sort(),
    );
    expect(raw.state.sessionToken).toBe('s1');

    const stored = localStorage.getItem('pos.session') ?? '';
    useSession.setState(useSession.getInitialState(), true);
    localStorage.setItem('pos.session', stored);
    expect(useSession.getState().deviceToken).toBeUndefined();
    await useSession.persist.rehydrate();
    const s = useSession.getState();
    expect(s.deviceToken).toBe('d1');
    expect(s.sessionToken).toBe('s1');
    expect(s.can('product.edit')).toBe(true);
  });
});
