import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { json, stubApi } from '@/test/mobile';
import { SetupPage } from './SetupPage';

const native = vi.hoisted(() => ({
  canPickFiles: vi.fn(() => true),
  pickBackupFile: vi.fn(() => Promise.resolve<string | null>('D:\\cu\\pos-full.posbak')),
  saveDeviceCredentials: vi.fn(() => Promise.resolve()),
}));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

beforeEach(() => useSession.setState(useSession.getInitialState(), true));
afterEach(() => vi.unstubAllGlobals());

describe('SetupPage', () => {
  it('Khôi phục từ bản sao lưu: gửi POST /setup/restore với path rồi tải lại kết nối', async () => {
    const calls = stubApi((c) =>
      c.method === 'POST' && c.path === '/api/v1/setup/restore'
        ? json(200, {
            store_id: 'st1',
            device_id: 'dv1',
            device_token: 'tok-moi',
            restore: {
              images_copied: 10,
              images_missing: 0,
              main_epoch: 2,
              restored: { file_name: 'pos-full.posbak', images_included: true, size_bytes: 1 },
            },
          })
        : undefined,
    );
    const root = new QueryClient();
    const invalidate = vi.spyOn(root, 'invalidateQueries');
    render(
      <QueryClientProvider client={root}>
        <ApiProvider baseUrl="http://127.0.0.1:47615" mode="main">
          <SetupPage />
        </ApiProvider>
      </QueryClientProvider>,
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: t.setup.restoreSubmit }));
    expect(await screen.findByText(t.setup.restorePathRequired)).toBeTruthy();

    await user.click(screen.getByRole('button', { name: t.setup.restorePick }));
    await waitFor(() =>
      expect(
        (screen.getByRole('textbox', { name: t.setup.restorePath }) as HTMLInputElement).value,
      ).toBe('D:\\cu\\pos-full.posbak'),
    );
    await user.click(screen.getByRole('button', { name: t.setup.restoreSubmit }));
    await waitFor(() =>
      expect(native.saveDeviceCredentials).toHaveBeenCalledWith('tok-moi', 'dv1', 'st1'),
    );
    expect(calls.find((c) => c.path === '/api/v1/setup/restore')?.body).toEqual({
      path: 'D:\\cu\\pos-full.posbak',
    });
    expect(useSession.getState().deviceToken).toBe('tok-moi');
    await waitFor(() => expect(invalidate).toHaveBeenCalledWith({ queryKey: ['connection'] }));
  });
});
