import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { json, loginAs, stubApi } from '@/test/mobile';
import type { Call } from '@/test/mobile';
import { RestoreDialog } from './RestoreDialog';
import type { RestoreSource } from './RestoreDialog';

const native = vi.hoisted(() => ({
  canPickFiles: vi.fn(() => true),
  pickBackupFile: vi.fn(() => Promise.resolve<string | null>('E:\\USB\\pos-2026.posbak')),
}));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

const d = t.backup.restoreDialog;

const REPORT = {
  images_copied: 3,
  images_missing: 0,
  main_epoch: 1,
  restored: { file_name: 'x.posbak', images_included: false, size_bytes: 1 },
};

function mount(source: RestoreSource): { calls: Call[]; onClose: ReturnType<typeof vi.fn> } {
  loginAs(['system.backup'], 'Chủ', 'Chủ cửa hàng');
  const calls = stubApi((c) =>
    c.method === 'POST' && c.path === '/api/v1/backups/restore' ? json(200, REPORT) : undefined,
  );
  const onClose = vi.fn();
  render(
    <ApiProvider baseUrl="http://127.0.0.1:47615" mode="main">
      <RestoreDialog source={source} onClose={onClose} />
    </ApiProvider>,
  );
  return { calls, onClose };
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  native.pickBackupFile.mockClear();
});
afterEach(() => vi.unstubAllGlobals());

describe('RestoreDialog', () => {
  it('hai bước: xem manifest → gõ KHÔI PHỤC mới bật nút → POST /backups/restore với file_name', async () => {
    const { calls, onClose } = mount({
      kind: 'list',
      backup: {
        file_name: 'pos-20261201-2200-daily.posbak',
        created_at: '2026-12-01T15:00:00Z',
        kind: 'daily',
        images_included: true,
        size_bytes: 1000,
        schema_version: 8,
        store_name: 'Tạp hoá Mẫu',
      },
    });
    expect(screen.getByText('Tạp hoá Mẫu')).toBeTruthy();
    expect(screen.getByText('8')).toBeTruthy();
    expect(screen.getByText(t.backup.withImages)).toBeTruthy();
    expect(screen.getByText(d.warning)).toBeTruthy();
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: d.next }));

    const submit = screen.getByRole('button', { name: d.submit });
    expect((submit as HTMLButtonElement).disabled).toBe(true);
    const word = screen.getByRole('textbox', { name: d.typeToConfirm(d.confirmWord) });
    await user.type(word, 'khôi phục');
    expect((submit as HTMLButtonElement).disabled).toBe(true);
    await user.clear(word);
    await user.type(word, d.confirmWord);
    expect((submit as HTMLButtonElement).disabled).toBe(false);
    await user.click(submit);

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.find((c) => c.path === '/api/v1/backups/restore')?.body).toEqual({
      file_name: 'pos-20261201-2200-daily.posbak',
    });
    // Máy chính đã xoá mọi phiên: về màn đăng nhập.
    expect(useSession.getState().sessionToken).toBeUndefined();
  });

  it('Chọn file… dùng pickBackupFile và gửi path', async () => {
    const { calls } = mount({ kind: 'file' });
    const user = userEvent.setup();
    const next = screen.getByRole('button', { name: d.next });
    expect((next as HTMLButtonElement).disabled).toBe(true);
    await user.click(screen.getByRole('button', { name: d.chooseFile }));
    expect(native.pickBackupFile).toHaveBeenCalledOnce();
    await waitFor(() => expect((next as HTMLButtonElement).disabled).toBe(false));
    await user.click(next);
    expect(screen.getByText('E:\\USB\\pos-2026.posbak')).toBeTruthy();
    await user.type(
      screen.getByRole('textbox', { name: d.typeToConfirm(d.confirmWord) }),
      d.confirmWord,
    );
    await user.click(screen.getByRole('button', { name: d.submit }));
    await waitFor(() =>
      expect(calls.find((c) => c.path === '/api/v1/backups/restore')?.body).toEqual({
        path: 'E:\\USB\\pos-2026.posbak',
      }),
    );
  });
});
