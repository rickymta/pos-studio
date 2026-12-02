import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { useToasts } from '@/lib/toast';
import type { DeviceMode } from '@/lib/native';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { json, loginAs, stubApi } from '@/test/mobile';
import type { Call, Handler } from '@/test/mobile';
import { BackupPage } from './BackupPage';
import type { BackupOverview } from './backupModel';

const native = vi.hoisted(() => ({
  canPickFiles: vi.fn(() => true),
  pickFolder: vi.fn(() => Promise.resolve<string | null>('E:\\SaoLuu')),
  checkUpdate: vi.fn(() =>
    Promise.resolve({ enabled: false, current_version: '0.1.0', available: null, error: null }),
  ),
}));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

const b = t.backup;
const recent = new Date(Date.now() - 3600_000).toISOString();

const OVERVIEW: BackupOverview = {
  items: [
    {
      file_name: 'pos-20261202-1000-daily.posbak',
      created_at: recent,
      kind: 'daily',
      images_included: false,
      size_bytes: 2 * 1024 * 1024,
      schema_version: 8,
      store_name: 'Tạp hoá Mẫu',
    },
    {
      file_name: 'hong.posbak',
      error: 'thiếu manifest.json',
      images_included: false,
      size_bytes: 10,
    },
  ],
  settings: { enabled: true, keep: 30, daily_at: '22:00', on_shift_close: true, dir: null },
  status: {
    dir_effective: 'C:\\data\\backups',
    running: false,
    clock_behind: false,
    last_ok: {
      file_name: 'pos-20261202-1000-daily.posbak',
      finished_at: recent,
      kind: 'daily',
      size_bytes: 2 * 1024 * 1024,
    },
  },
};

function mount(mode: DeviceMode, handler: Handler = () => undefined): Call[] {
  loginAs(['system.backup'], 'Chủ', 'Chủ cửa hàng');
  const calls = stubApi((c) => {
    const out = handler(c);
    if (out) return out;
    if (c.method === 'GET' && c.path === '/api/v1/backups') return json(200, OVERVIEW);
    return undefined;
  });
  render(
    <ApiProvider baseUrl="http://127.0.0.1:47615" mode={mode}>
      <BackupPage />
    </ApiProvider>,
  );
  return calls;
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useToasts.setState({ items: [] });
  native.pickFolder.mockClear();
});
afterEach(() => vi.unstubAllGlobals());

describe('BackupPage', () => {
  it('liệt kê bản sao lưu; Sao lưu ngay có tuỳ chọn kèm ảnh gửi include_images', async () => {
    const calls = mount('main', (c) =>
      c.method === 'POST' && c.path === '/api/v1/backups'
        ? json(201, { ...OVERVIEW.items[0], file_name: 'pos-moi.posbak', images_included: true })
        : undefined,
    );
    expect(
      await screen.findByText('pos-20261202-1000-daily.posbak', { selector: 'div' }),
    ).toBeTruthy();
    expect(screen.getAllByText(b.kinds.daily).length).toBeGreaterThan(0);
    expect(screen.getByText(b.broken('thiếu manifest.json'))).toBeTruthy();
    expect(screen.getAllByText('2 MB').length).toBeGreaterThan(0);
    // Thư mục mặc định không có cảnh báo cùng ổ trong dữ liệu mẫu; có cập nhật trên desktop.
    expect(screen.getByRole('heading', { name: t.update.title })).toBeTruthy();

    const user = userEvent.setup();
    await user.click(screen.getByRole('checkbox', { name: b.includeImages }));
    await user.click(screen.getByRole('button', { name: b.backupNow }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === 'POST' && c.path === '/api/v1/backups')?.body).toEqual({
        include_images: true,
      }),
    );
    await waitFor(() =>
      expect(useToasts.getState().items.map((i) => i.message)).toContain(
        b.created('pos-moi.posbak'),
      ),
    );
  });

  it('Lưu cài đặt gửi keep / daily_at; lỗi field dir hiện nguyên văn reason', async () => {
    let attempt = 0;
    const calls = mount('main', (c) => {
      if (c.method !== 'PUT' || c.path !== '/api/v1/backups/settings') return undefined;
      attempt += 1;
      if (attempt === 1) return json(200, c.body);
      return json(400, {
        code: 'VALIDATION_FAILED',
        message: 'Dữ liệu không hợp lệ',
        details: { field: 'dir', reason: 'không ghi được vào thư mục E:\\SaoLuu' },
      });
    });
    await screen.findByText(b.settingsTitle);
    const user = userEvent.setup();
    const keep = screen.getByRole('textbox', { name: b.keep });
    await user.clear(keep);
    await user.type(keep, '400');
    await user.click(screen.getByRole('button', { name: t.common.save }));
    expect(await screen.findByText(b.invalidKeep)).toBeTruthy();
    expect(calls.some((c) => c.method === 'PUT')).toBe(false);

    await user.clear(keep);
    await user.type(keep, '7');
    const daily = screen.getByRole('textbox', { name: b.dailyAt });
    await user.clear(daily);
    await user.type(daily, '23:30');
    await user.click(screen.getByRole('button', { name: t.common.save }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === 'PUT')?.body).toEqual({
        enabled: true,
        dir: null,
        keep: 7,
        daily_at: '23:30',
        on_shift_close: true,
      }),
    );

    // Chọn thư mục bằng hộp thoại của vỏ; máy chính từ chối thư mục → lỗi nguyên văn dưới ô.
    await user.click(screen.getByRole('button', { name: b.pickFolder }));
    expect(native.pickFolder).toHaveBeenCalledWith(b.pickFolderTitle);
    await waitFor(() =>
      expect(
        (screen.getByRole('textbox', { name: (n) => n.startsWith(b.dir) }) as HTMLInputElement)
          .value,
      ).toBe('E:\\SaoLuu'),
    );
    await user.click(screen.getByRole('button', { name: t.common.save }));
    expect(await screen.findByText('không ghi được vào thư mục E:\\SaoLuu')).toBeTruthy();
    expect(calls.filter((c) => c.method === 'PUT').at(-1)?.body).toMatchObject({
      dir: 'E:\\SaoLuu',
    });
  });

  it('ở quầy phụ: không có Chọn thư mục và không có Khôi phục', async () => {
    mount('counter');
    await screen.findByText(b.settingsTitle);
    expect(screen.queryByRole('button', { name: b.pickFolder })).toBeNull();
    expect(screen.queryByRole('textbox', { name: (n) => n.startsWith(b.dir) })).toBeNull();
    expect(screen.getByText(b.dirMainOnly)).toBeTruthy();
    expect(screen.queryByRole('button', { name: b.restoreFromFile })).toBeNull();
    expect(screen.queryByRole('button', { name: new RegExp(`^${b.restore}`) })).toBeNull();
    expect(screen.getByText(b.restoreMainOnly)).toBeTruthy();
    // Danh sách không có nút khôi phục.
    const list = screen.getByRole('table');
    expect(within(list).queryAllByRole('button')).toHaveLength(0);
  });
});
