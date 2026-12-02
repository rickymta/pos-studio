import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import type { UpdateInfo, UpdateProgress } from '@/lib/native';
import { vi as t } from '@/locales/vi';
import { UpdateSection } from './UpdateSection';

const native = vi.hoisted(() => {
  const state: { progress?: (p: UpdateProgress) => void; finish?: () => void } = {};
  return {
    state,
    checkUpdate: vi.fn<() => Promise<UpdateInfo>>(),
    installUpdate: vi.fn(
      () =>
        new Promise<void>((resolve) => {
          state.finish = resolve;
        }),
    ),
    onUpdateProgress: vi.fn((cb: (p: UpdateProgress) => void) => {
      state.progress = cb;
      return Promise.resolve(() => {});
    }),
  };
});
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

const u = t.update;

function mount() {
  render(
    <ApiProvider baseUrl="http://127.0.0.1:47615" mode="main">
      <UpdateSection />
    </ApiProvider>,
  );
}

describe('UpdateSection', () => {
  it('enabled false → thông báo cài tay; có bản mới → Cập nhật ngay gọi installUpdate, hiện tiến độ', async () => {
    native.checkUpdate.mockResolvedValueOnce({
      enabled: false,
      current_version: '0.1.0',
      available: null,
      error: null,
    });
    mount();
    expect(await screen.findByText(u.disabled)).toBeTruthy();
    expect(screen.getByText(u.current('0.1.0'))).toBeTruthy();
    expect(screen.queryByRole('button', { name: u.check })).toBeNull();
    expect(screen.queryByRole('button', { name: u.installNow })).toBeNull();
    document.body.innerHTML = '';

    native.checkUpdate.mockResolvedValueOnce({
      enabled: true,
      current_version: '0.1.0',
      available: { version: '0.2.0', date: '2027-01-15T08:00:00Z', notes: 'Sửa lỗi in hoá đơn' },
      error: null,
    });
    mount();
    expect(await screen.findByText(u.available('0.2.0'))).toBeTruthy();
    expect(screen.getByText('Sửa lỗi in hoá đơn')).toBeTruthy();
    // Máy chính: báo sẽ sao lưu, tắt máy chủ.
    expect(screen.getByText(u.mainWarning)).toBeTruthy();
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: u.installNow }));
    const confirm = await screen.findByRole('alertdialog', { name: u.confirmTitle });
    expect(native.installUpdate).not.toHaveBeenCalled();
    await user.click(within(confirm).getByRole('button', { name: u.installNow }));
    await waitFor(() => expect(native.installUpdate).toHaveBeenCalledOnce());
    expect(native.onUpdateProgress).toHaveBeenCalledOnce();
    act(() => native.state.progress?.({ downloaded: 1024 * 1024, total: 4 * 1024 * 1024 }));
    expect(screen.getByText(u.progress('1 MB', '4 MB'))).toBeTruthy();
    act(() => native.state.finish?.());
  });
});
