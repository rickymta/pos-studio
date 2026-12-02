import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import type { StandbyInfo } from '@/lib/native';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { json, loginAs, stubApi } from '@/test/mobile';
import { StandbySection } from './StandbySection';

const IDLE: StandbyInfo = {
  state: { kind: 'not_standby' },
  last_seq: null,
  head_seq: null,
  applied_at: null,
  store_id: null,
  error: null,
  snapshots: 0,
  replica: null,
};

const native = vi.hoisted(() => ({
  standbyStatus: vi.fn(),
  standbyRefresh: vi.fn(() => Promise.resolve()),
  canStandby: vi.fn(() => true),
}));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

const SELF = { id: 'q1', name: 'Quầy 1', kind: 'counter' };

function mount() {
  return render(
    <ApiProvider baseUrl="http://192.168.1.10:47615" mode="counter">
      <StandbySection />
    </ApiProvider>,
  );
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  native.standbyStatus.mockReset();
  native.standbyStatus.mockResolvedValue(IDLE);
  native.standbyRefresh.mockClear();
});
afterEach(() => vi.unstubAllGlobals());

describe('StandbySection', () => {
  it('Dùng máy này làm máy dự phòng: PUT /replica/standby với device_id của máy này rồi gọi standbyRefresh', async () => {
    let standby: { device_id: string } | null = null;
    const calls = stubApi((c) => {
      if (c.path === '/api/v1/auth/me') {
        const s = useSession.getState();
        return json(200, { user: s.user, permissions: s.permissions, device: SELF });
      }
      if (c.path === '/api/v1/replica/status') {
        return json(200, {
          standby: standby && {
            ...standby,
            name: 'Quầy 1',
            state: 'never',
            acked_seq: 0,
            head_seq: 3,
            lag_rows: 3,
            connected: false,
            since: new Date().toISOString(),
          },
        });
      }
      if (c.path === '/api/v1/replica/standby' && c.method === 'PUT') {
        standby = c.body as { device_id: string };
        return json(200, {});
      }
      return undefined;
    });
    loginAs(['system.backup'], 'Chủ', 'Chủ cửa hàng');
    mount();

    const section = await screen.findByRole('region', { name: t.standby.title });
    expect(await within(section).findByText(t.standby.states.notStandby)).toBeTruthy();
    expect(within(section).getByText(t.standby.noReplica)).toBeTruthy();
    // Chưa có bản sao: không có nút nâng.
    expect(within(section).queryByRole('button', { name: t.standby.promote })).toBeNull();

    const btn = await within(section).findByRole('button', { name: t.standby.designateSelf });
    await waitFor(() => expect((btn as HTMLButtonElement).disabled).toBe(false));
    native.standbyStatus.mockResolvedValue({ ...IDLE, state: { kind: 'connecting' } });
    await userEvent.click(btn);

    await waitFor(() => expect(native.standbyRefresh).toHaveBeenCalled());
    expect(calls.find((c) => c.method === 'PUT')?.body).toEqual({ device_id: 'q1' });
    expect(await within(section).findByText(t.standby.isStandby)).toBeTruthy();
    expect(within(section).getByRole('button', { name: t.standby.undesignate })).toBeTruthy();
  });

  it('có bản sao → hiện dữ liệu tới lúc nào và nút Nâng (kể cả người không có system.backup); lỗi SCHEMA_MISMATCH', async () => {
    native.standbyStatus.mockResolvedValue({
      ...IDLE,
      state: { kind: 'paused', code: 'SCHEMA_MISMATCH' },
      replica: {
        store_id: 's1',
        store_name: 'Tạp hoá Mẫu',
        last_seq: 9,
        applied_at: '2026-12-02T03:04:05Z',
        source_url: null,
      },
    });
    const calls = stubApi();
    loginAs(['sale.sell'], 'Thu ngân', 'Thu ngân');
    mount();
    const section = await screen.findByRole('region', { name: t.standby.title });
    expect(await within(section).findByText(t.standby.paused.SCHEMA_MISMATCH)).toBeTruthy();
    expect(within(section).getByRole('button', { name: t.standby.promote })).toBeTruthy();
    expect(within(section).queryByRole('button', { name: t.standby.designateSelf })).toBeNull();
    expect(calls.some((c) => c.path === '/api/v1/replica/status')).toBe(false);

    await userEvent.click(within(section).getByRole('button', { name: t.standby.promote }));
    expect(screen.getByRole('dialog', { name: t.promote.title })).toBeTruthy();
  });
});
