import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { StandbyInfo } from '@/lib/native';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { PromoteWizard } from './PromoteWizard';

const native = vi.hoisted(() => ({ promoteStandby: vi.fn() }));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

const INFO: StandbyInfo = {
  state: { kind: 'connecting' },
  last_seq: 42,
  head_seq: null,
  applied_at: null,
  store_id: 's1',
  error: 'connection refused',
  snapshots: 1,
  replica: {
    store_id: 's1',
    store_name: 'Tạp hoá Mẫu',
    last_seq: 42,
    applied_at: new Date(Date.now() - 60_000).toISOString(),
    source_url: 'http://192.168.1.10:47615',
  },
};

function mount(info: StandbyInfo = INFO) {
  const onPromoted = vi.fn();
  const onClose = vi.fn();
  render(<PromoteWizard info={info} onClose={onClose} onPromoted={onPromoted} />);
  return { onPromoted, onClose };
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useSession.setState({ deviceToken: 'tok-q', sessionToken: 'cu' });
  native.promoteStandby.mockReset();
});

describe('PromoteWizard', () => {
  it('bước 2 chỉ bật khi tên cửa hàng khớp; MAIN_STILL_RUNNING hiện giải thích; thành công tải lại kết nối', async () => {
    const user = userEvent.setup();
    const { onPromoted } = mount();
    const dialog = screen.getByRole('dialog', { name: t.promote.title });
    // Bước 1: dữ liệu tới lúc nào + cảnh báo.
    expect(within(dialog).getByText(/^Bản sao trên máy này có dữ liệu tới/)).toBeTruthy();
    expect(within(dialog).getByRole('note').textContent).toContain(
      'Chỉ nâng khi máy chính đã hỏng hoặc đã tắt',
    );
    await user.click(within(dialog).getByRole('button', { name: t.promote.next }));

    const submit = within(dialog).getByRole('button', { name: t.promote.submit });
    await user.type(within(dialog).getByLabelText(t.promote.username), 'chu');
    await user.type(within(dialog).getByLabelText(t.promote.password), 'matkhau123');
    await user.type(within(dialog).getByLabelText(t.promote.storeName), 'Tạp hoá');
    expect((submit as HTMLButtonElement).disabled).toBe(true);
    await user.type(within(dialog).getByLabelText(t.promote.storeName), ' mẫu');
    expect((submit as HTMLButtonElement).disabled).toBe(false);

    native.promoteStandby.mockRejectedValueOnce('MAIN_STILL_RUNNING');
    await user.click(submit);
    expect(await within(dialog).findByText(t.promote.errors.MAIN_STILL_RUNNING)).toBeTruthy();
    expect(native.promoteStandby).toHaveBeenCalledWith('chu', 'matkhau123', 'Tạp hoá mẫu');
    expect(onPromoted).not.toHaveBeenCalled();

    native.promoteStandby.mockResolvedValueOnce({
      mode: 'main',
      base_url: 'http://127.0.0.1:47615',
      app_version: '0.1.0',
      device_token: 'tok-q',
      device_id: 'q1',
      store_id: 's1',
    });
    await user.click(within(dialog).getByRole('button', { name: t.promote.submit }));
    await waitFor(() => expect(onPromoted).toHaveBeenCalled());
    // Phiên của máy chính cũ bị bỏ (mọi người đăng nhập lại), token giữ (nay là token máy chính).
    expect(useSession.getState().sessionToken).toBeUndefined();
    expect(useSession.getState().deviceToken).toBe('tok-q');
  });

  it('chưa có bản sao → không qua được bước 1; bản sao cũ hơn 24 giờ → cảnh báo đỏ', () => {
    const a = render(
      <PromoteWizard info={{ ...INFO, replica: null }} onClose={() => {}} onPromoted={() => {}} />,
    );
    expect(screen.getByText(t.standby.noReplicaBlock)).toBeTruthy();
    expect(
      (screen.getByRole('button', { name: t.promote.next }) as HTMLButtonElement).disabled,
    ).toBe(true);
    a.unmount();

    const old = {
      ...INFO.replica!,
      applied_at: new Date(Date.now() - 30 * 3600_000).toISOString(),
    };
    render(
      <PromoteWizard info={{ ...INFO, replica: old }} onClose={() => {}} onPromoted={() => {}} />,
    );
    expect(screen.getByText(t.standby.staleReplica)).toBeTruthy();
    expect(
      (screen.getByRole('button', { name: t.promote.next }) as HTMLButtonElement).disabled,
    ).toBe(false);
  });

  it('lần nâng trước dừng giữa chừng → báo sẽ làm tiếp, vẫn nâng được', () => {
    mount({ ...INFO, replica: { ...INFO.replica!, promoted: true } });
    expect(screen.getByText(t.promote.resume)).toBeTruthy();
    expect(
      (screen.getByRole('button', { name: t.promote.next }) as HTMLButtonElement).disabled,
    ).toBe(false);
  });
});
