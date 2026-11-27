import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { FindServerPage } from './FindServerPage';

const native = vi.hoisted(() => ({
  canDiscover: vi.fn(() => false),
  discoverServers: vi.fn(() => Promise.resolve([] as unknown[])),
  setMode: vi.fn(() => Promise.resolve({ mode: 'counter', base_url: 'x', app_version: '0.1.0' })),
}));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function stubHealth(health: Record<string, unknown> | null) {
  const urls: string[] = [];
  const fn = vi.fn((input: RequestInfo | URL) => {
    urls.push(String(input));
    if (!health) return Promise.reject(new TypeError('Failed to fetch'));
    return Promise.resolve(json(200, health));
  });
  vi.stubGlobal('fetch', fn);
  return urls;
}

const HEALTH = {
  api_version: '1',
  app_version: '0.1.0',
  setup_required: false,
  store_id: 's1',
  store_name: 'Tạp hoá Mẫu',
};

beforeEach(() => {
  native.canDiscover.mockReturnValue(false);
  native.discoverServers.mockReset().mockResolvedValue([]);
  native.setMode.mockClear();
  useSession.setState(useSession.getInitialState(), true);
});
afterEach(() => vi.unstubAllGlobals());

describe('FindServerPage', () => {
  it('nhập 192.168.1.10 → gọi health tại http://192.168.1.10:47615 rồi setMode("counter", url)', async () => {
    const urls = stubHealth(HEALTH);
    useSession.setState({ deviceToken: 'token-cua-may-chinh', sessionToken: 's' });
    const onDone = vi.fn();
    render(<FindServerPage onDone={onDone} />);
    expect(screen.queryByText(t.connect.found)).toBeNull();
    await userEvent.type(screen.getByPlaceholderText(t.connect.manualPlaceholder), '192.168.1.10');
    await userEvent.click(screen.getByRole('button', { name: t.connect.connect }));
    await waitFor(() => expect(onDone).toHaveBeenCalled());
    expect(urls).toEqual(['http://192.168.1.10:47615/api/v1/health']);
    expect(native.setMode).toHaveBeenCalledWith('counter', 'http://192.168.1.10:47615');
    // Quầy phụ phải tự ghép nối: không giữ token thiết bị cũ trong phiên.
    expect(useSession.getState().deviceToken).toBeUndefined();
  });

  it('health api_version "2" → hiện "Cần cập nhật ứng dụng trên thiết bị này"', async () => {
    stubHealth({ ...HEALTH, api_version: '2', app_version: '0.3.0' });
    const onDone = vi.fn();
    render(<FindServerPage onDone={onDone} />);
    await userEvent.type(screen.getByPlaceholderText(t.connect.manualPlaceholder), '10.0.0.5:5000');
    await userEvent.click(screen.getByRole('button', { name: t.connect.connect }));
    expect(
      await screen.findByText(/Cần cập nhật ứng dụng trên thiết bị này lên bản 0\.3\.0/),
    ).toBeTruthy();
    expect(native.setMode).not.toHaveBeenCalled();
    expect(onDone).not.toHaveBeenCalled();
  });

  it('máy chính chưa thiết lập, không kết nối được, địa chỉ sai → báo, không lưu', async () => {
    stubHealth({ ...HEALTH, setup_required: true, store_id: null, store_name: null });
    render(<FindServerPage onDone={vi.fn()} />);
    const box = screen.getByPlaceholderText(t.connect.manualPlaceholder);
    await userEvent.type(box, '10.0.0.5');
    await userEvent.click(screen.getByRole('button', { name: t.connect.connect }));
    expect(await screen.findByText(t.connect.notSetUp)).toBeTruthy();

    stubHealth(null);
    await userEvent.click(screen.getByRole('button', { name: t.connect.connect }));
    expect(await screen.findByText(t.connect.unreachableUrl('http://10.0.0.5:47615'))).toBeTruthy();

    await userEvent.clear(box);
    await userEvent.type(box, 'http://[[::1]junk');
    await userEvent.click(screen.getByRole('button', { name: t.connect.connect }));
    expect(await screen.findByText(t.connect.invalidUrl)).toBeTruthy();
    expect(native.setMode).not.toHaveBeenCalled();
  });

  it('(Tauri giả) danh sách discoverServers hiện tên cửa hàng; bấm chọn → kiểm health', async () => {
    native.canDiscover.mockReturnValue(true);
    native.discoverServers.mockResolvedValue([
      {
        instance: 'POS Studio 12345678',
        store_id: 's1',
        store_name: 'Tạp hoá Mẫu',
        api_version: '1',
        app_version: '0.1.0',
        urls: ['http://10.0.0.9:47615', 'http://192.168.1.10:47615'],
      },
    ]);
    // Địa chỉ đầu không trả lời, địa chỉ sau được.
    const urls: string[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn((input: RequestInfo | URL) => {
        urls.push(String(input));
        return String(input).startsWith('http://10.0.0.9')
          ? Promise.reject(new TypeError('Failed to fetch'))
          : Promise.resolve(json(200, HEALTH));
      }),
    );
    const onDone = vi.fn();
    render(<FindServerPage onDone={onDone} />);
    expect(screen.getByText(t.connect.searching)).toBeTruthy();
    expect(native.discoverServers).toHaveBeenCalledWith(3000);
    await userEvent.click(await screen.findByText('Tạp hoá Mẫu'));
    await waitFor(() => expect(onDone).toHaveBeenCalled());
    expect(urls).toEqual([
      'http://10.0.0.9:47615/api/v1/health',
      'http://192.168.1.10:47615/api/v1/health',
    ]);
    expect(native.setMode).toHaveBeenCalledWith('counter', 'http://192.168.1.10:47615');

    await userEvent.click(screen.getByRole('button', { name: t.connect.searchAgain }));
    await waitFor(() => expect(native.discoverServers).toHaveBeenCalledTimes(2));
  });
});
