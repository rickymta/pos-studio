import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { hitOf } from '@/features/pos/pos.fixtures';
import { freshPosState, POS_STORAGE_KEY, usePosStore } from '@/features/pos/posStore';
import { ApiProvider } from '@/lib/api/hooks';
import type { DeviceMode } from '@/lib/native';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { ThisDeviceSection } from './ThisDeviceSection';

const native = vi.hoisted(() => ({
  forgetServer: vi.fn(() => Promise.resolve({ mode: null, base_url: null, app_version: 'x' })),
}));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

const s = t.thisDevice;

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function mount(mode: DeviceMode, permissions: string[]) {
  vi.stubGlobal(
    'fetch',
    vi.fn(() =>
      Promise.resolve(
        json(200, {
          user: { id: 'u1', username: 'chu', display_name: 'Chủ' },
          permissions,
          device: { id: 'q1', name: 'Quầy 1', kind: mode === 'main' ? 'main' : 'counter' },
        }),
      ),
    ),
  );
  useSession.setState({ deviceToken: 'd1', sessionToken: 's1', permissions });
  return render(
    <ApiProvider baseUrl="http://192.168.1.10:47615" mode={mode}>
      <ThisDeviceSection />
    </ApiProvider>,
  );
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  usePosStore.setState(freshPosState());
  native.forgetServer.mockClear();
});
afterEach(() => vi.unstubAllGlobals());

describe('ThisDeviceSection', () => {
  it('quầy phụ có quyền thấy Quên máy chính; xác nhận gọi forgetServer và xoá pos.tabs.v1', async () => {
    usePosStore.getState().addLookup(hitOf());
    expect(localStorage.getItem(POS_STORAGE_KEY)).toContain('Coca lon');
    mount('counter', ['system.devices', 'system.settings']);
    expect(await screen.findByText('Quầy 1')).toBeTruthy();
    expect(screen.getAllByText(t.devices.kinds.counter)).toHaveLength(2); // loại + chế độ
    expect(screen.getByText('http://192.168.1.10:47615')).toBeTruthy();
    const user = userEvent.setup();

    await user.click(screen.getByRole('button', { name: s.forget }));
    const confirm = await screen.findByRole('alertdialog', { name: s.forgetTitle });
    expect(within(confirm).getByText(s.forgetBodyTabs)).toBeTruthy();
    expect(native.forgetServer).not.toHaveBeenCalled();
    await user.click(within(confirm).getByRole('button', { name: s.forget }));

    await waitFor(() => expect(native.forgetServer).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(useSession.getState().deviceToken).toBeUndefined());
    expect(useSession.getState().sessionToken).toBeUndefined();
    expect(localStorage.getItem(POS_STORAGE_KEY)).toBeNull();
    expect(usePosStore.getState().tabs.every((x) => x.lines.length === 0)).toBe(true);
  });

  it('không còn hoá đơn chờ thì không cảnh báo xoá; thiếu quyền hoặc máy chính thì không có nút', async () => {
    const a = mount('counter', ['system.devices']);
    await screen.findByText('Quầy 1');
    await userEvent.click(screen.getByRole('button', { name: s.forget }));
    const confirm = await screen.findByRole('alertdialog', { name: s.forgetTitle });
    expect(within(confirm).getByText(s.forgetBody)).toBeTruthy();
    await userEvent.click(within(confirm).getByRole('button', { name: t.common.cancel }));
    a.unmount();

    const b = mount('counter', ['system.settings']);
    await screen.findByText('Quầy 1');
    expect(screen.queryByRole('button', { name: s.forget })).toBeNull();
    b.unmount();

    mount('main', ['system.devices', 'system.settings']);
    await screen.findByText('Quầy 1');
    expect(screen.queryByRole('button', { name: s.forget })).toBeNull();
    expect(screen.queryByText(s.server)).toBeNull();
    expect(native.forgetServer).not.toHaveBeenCalled();
  });
});
