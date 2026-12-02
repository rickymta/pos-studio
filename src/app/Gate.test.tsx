import { QueryClientProvider, useQueryClient } from '@tanstack/react-query';
import type { QueryClient } from '@tanstack/react-query';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider, createQueryClient } from '@/lib/api/hooks';
import type { ConnectionInfo } from '@/lib/native';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { App } from './App';
import { Gate } from './Gate';
import { loadConnection } from './loadConnection';

const native = vi.hoisted(() => ({
  getConnection: vi.fn(),
  saveDeviceCredentials: vi.fn(() => Promise.resolve()),
  deviceHostname: vi.fn(() => Promise.resolve('QUAY-1')),
  canDiscover: vi.fn(() => false),
  clearDeviceCredentials: vi.fn(() => Promise.resolve()),
  demoteToCounter: vi.fn(),
  setMode: vi.fn(),
  rediscoverServer: vi.fn(),
}));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const HEALTH = {
  api_version: '1',
  app_version: '0.1.0',
  setup_required: false,
  store_id: 's1',
  store_name: 'Tạp hoá Mẫu',
};

type Routes = Record<string, () => Response | Promise<Response>>;

function stub(routes: Routes) {
  const calls: { path: string; method: string; body?: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const path = new URL(String(input)).pathname;
      const method = init?.method ?? 'GET';
      calls.push({ path, method, body: init?.body ? JSON.parse(String(init.body)) : undefined });
      const r = routes[`${method} ${path}`];
      return r
        ? Promise.resolve(r())
        : Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'x' }));
    }),
  );
  return calls;
}

function mount(conn: Pick<ConnectionInfo, 'mode' | 'store_id'>) {
  return render(
    <ApiProvider baseUrl="http://10.0.0.5:47615" mode={conn.mode}>
      <Gate conn={conn} />
    </ApiProvider>,
  );
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  native.saveDeviceCredentials.mockClear();
  native.clearDeviceCredentials.mockClear();
});
afterEach(() => vi.unstubAllGlobals());

describe('Gate', () => {
  it('quầy phụ không token → PairPage; store_id khác → màn khác cửa hàng; setup_required ở quầy phụ không hiện SetupPage', async () => {
    stub({ 'GET /api/v1/health': () => json(200, HEALTH) });
    const a = mount({ mode: 'counter', store_id: null });
    expect(await screen.findByText('Ghép nối với Tạp hoá Mẫu')).toBeTruthy();
    a.unmount();

    useSession.setState({ deviceToken: 'd1' });
    const b = mount({ mode: 'counter', store_id: 'khac' });
    expect(
      await screen.findByText('Địa chỉ này là máy chính của cửa hàng khác (Tạp hoá Mẫu)'),
    ).toBeTruthy();
    expect(screen.getByRole('button', { name: t.connect.changeServer })).toBeTruthy();
    b.unmount();

    stub({
      'GET /api/v1/health': () =>
        json(200, { ...HEALTH, setup_required: true, store_id: null, store_name: null }),
    });
    mount({ mode: 'counter', store_id: null });
    expect(await screen.findByText(t.connect.notSetUp)).toBeTruthy();
    expect(screen.queryByText(t.setup.title)).toBeNull();
  });

  it('Gate: chế độ mobile không token → PairPage; setup_required → NotSetUpScreen, không SetupPage', async () => {
    const calls = stub({
      'GET /api/v1/health': () => json(200, HEALTH),
      'POST /api/v1/devices/pair': () =>
        json(200, {
          device_id: 'dev-3',
          device_token: 'tok-3',
          kind: 'mobile',
          name: 'Điện thoại',
          replaced: false,
          store_id: 's1',
          store_name: 'Tạp hoá Mẫu',
        }),
    });
    const a = mount({ mode: 'mobile', store_id: null });
    expect(await screen.findByText('Ghép nối với Tạp hoá Mẫu')).toBeTruthy();
    await userEvent.type(screen.getByLabelText(t.pair.code), '482913');
    await userEvent.click(screen.getByRole('button', { name: t.pair.submit }));
    // Ghép xong → đăng nhập (điện thoại mặc định dùng PIN).
    expect(await screen.findByLabelText(t.login.pin)).toBeTruthy();
    expect(calls.find((c) => c.path === '/api/v1/devices/pair')?.body).toMatchObject({
      code: '482913',
      kind: 'mobile',
    });
    a.unmount();

    useSession.setState(useSession.getInitialState(), true);
    stub({
      'GET /api/v1/health': () =>
        json(200, { ...HEALTH, setup_required: true, store_id: null, store_name: null }),
    });
    const b = mount({ mode: 'mobile', store_id: null });
    expect(await screen.findByText(t.connect.notSetUp)).toBeTruthy();
    expect(screen.queryByText(t.setup.title)).toBeNull();
    b.unmount();

    // Có token mà máy chính là cửa hàng khác → màn khác cửa hàng.
    useSession.setState({ deviceToken: 'd1' });
    stub({ 'GET /api/v1/health': () => json(200, HEALTH) });
    mount({ mode: 'mobile', store_id: 'khac' });
    expect(
      await screen.findByText('Địa chỉ này là máy chính của cửa hàng khác (Tạp hoá Mẫu)'),
    ).toBeTruthy();
  });

  it('quầy phụ có token, đúng cửa hàng → đăng nhập hiện tên thiết bị và máy chính', async () => {
    stub({ 'GET /api/v1/health': () => json(200, HEALTH) });
    useSession.setState({ deviceToken: 'd1', deviceName: 'Quầy 1' });
    mount({ mode: 'counter', store_id: 's1' });
    expect(await screen.findByText('Quầy 1')).toBeTruthy();
    expect(screen.getByText('Máy chính: Tạp hoá Mẫu')).toBeTruthy();
    expect(screen.getByRole('button', { name: t.login.submit })).toBeTruthy();
  });

  it('quầy phụ mất kết nối → màn không kết nối được, có Thử lại, không có Đổi máy chính', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(() => Promise.reject(new TypeError('Failed to fetch'))),
    );
    useSession.setState({ deviceToken: 'd1' });
    mount({ mode: 'counter', store_id: 's1' });
    expect(
      await screen.findByText(t.connect.unreachableTitle('http://10.0.0.5:47615'), undefined, {
        timeout: 3000,
      }),
    ).toBeTruthy();
    expect(screen.getByRole('button', { name: t.common.retry })).toBeTruthy();
    expect(screen.queryByRole('button', { name: t.connect.changeServer })).toBeNull();
    expect(screen.queryByRole('button', { name: t.connect.rediscover })).toBeNull();
  });

  it('màn không kết nối được giữ nguyên khi tự thử lại: hộp "Đổi địa chỉ" đang mở không bị đóng', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(() => Promise.reject(new TypeError('Failed to fetch'))),
    );
    useSession.setState({ deviceToken: 'd1' });
    let qc: QueryClient | undefined;
    function Probe() {
      qc = useQueryClient();
      return null;
    }
    render(
      <ApiProvider baseUrl="http://10.0.0.5:47615" mode="counter">
        <Probe />
        <Gate conn={{ mode: 'counter', store_id: 's1' }} />
      </ApiProvider>,
    );
    const title = t.connect.unreachableTitle('http://10.0.0.5:47615');
    expect(await screen.findByText(title, undefined, { timeout: 3000 })).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: t.connect.changeAddress }));
    expect(await screen.findByRole('dialog', { name: t.connect.changeAddressTitle })).toBeTruthy();
    // Lần tự thử lại (query chưa có data → TanStack đưa về `pending`) vẫn lỗi.
    let refetch: Promise<unknown> | undefined;
    act(() => {
      refetch = qc!.refetchQueries({ queryKey: ['health'] });
    });
    expect(screen.queryByText(t.app.loading)).toBeNull();
    await act(async () => {
      await refetch;
    });
    expect(screen.getByText(title)).toBeTruthy();
    expect(screen.getByRole('dialog', { name: t.connect.changeAddressTitle })).toBeTruthy();
  });

  it('đã có /health mà lần hỏi lại chạy nền lỗi → giữ nguyên màn hình (không thay bằng màn lỗi)', async () => {
    let fail = false;
    stub({
      'GET /api/v1/health': () =>
        fail ? Promise.reject(new TypeError('Failed to fetch')) : json(200, HEALTH),
    });
    useSession.setState({ deviceToken: 'd1', deviceName: 'Quầy 1' });
    let qc: QueryClient | undefined;
    function Probe() {
      qc = useQueryClient();
      return null;
    }
    render(
      <ApiProvider baseUrl="http://10.0.0.5:47615" mode="counter">
        <Probe />
        <Gate conn={{ mode: 'counter', store_id: 's1' }} />
      </ApiProvider>,
    );
    expect(await screen.findByRole('button', { name: t.login.submit })).toBeTruthy();
    fail = true;
    // Hỏi lại /health (vd. khi đổi cửa sổ): fetch hỏng, TanStack giữ data và bật isError.
    await act(async () => {
      await qc!.refetchQueries({ queryKey: ['health'] });
    });
    expect(qc!.getQueryState(['health'])?.status).toBe('error');
    // TanStack báo cho observer qua setTimeout(0): chờ Gate dựng lại.
    await act(() => new Promise((r) => setTimeout(r, 20)));
    expect(screen.getByRole('button', { name: t.login.submit })).toBeTruthy();
    expect(screen.queryByText(t.connect.unreachableTitle('http://10.0.0.5:47615'))).toBeNull();
  });

  it('quầy phụ ở màn đăng nhập: "Đổi máy chính / ghép nối lại" hỏi trước rồi về màn ghép nối, giữ tên', async () => {
    stub({ 'GET /api/v1/health': () => json(200, HEALTH) });
    useSession.setState({ deviceToken: 'd1', deviceName: 'Quầy 1' });
    mount({ mode: 'counter', store_id: 's1' });
    await userEvent.click(await screen.findByRole('button', { name: t.login.repair }));
    const dialog = await screen.findByRole('alertdialog', { name: t.login.repairTitle });
    expect(useSession.getState().deviceToken).toBe('d1');
    await userEvent.click(within(dialog).getByRole('button', { name: t.login.repairSubmit }));
    expect(await screen.findByText('Ghép nối với Tạp hoá Mẫu')).toBeTruthy();
    expect(native.clearDeviceCredentials).toHaveBeenCalled();
    expect(useSession.getState().deviceToken).toBeUndefined();
    expect(screen.getByDisplayValue('Quầy 1')).toBeTruthy();
    expect(screen.queryByText(t.pair.revoked)).toBeNull();
    expect(screen.queryByText(t.pair.unknown)).toBeNull();
  });

  it('máy chính không có nút ghép nối lại ở màn đăng nhập', async () => {
    stub({ 'GET /api/v1/health': () => json(200, HEALTH) });
    useSession.setState({ deviceToken: 'd1' });
    mount({ mode: 'main', store_id: 's1' });
    expect(await screen.findByRole('button', { name: t.login.submit })).toBeTruthy();
    expect(screen.queryByRole('button', { name: t.login.repair })).toBeNull();
  });

  it('đăng nhập trên quầy phụ nhận DEVICE_UNKNOWN → về màn ghép nối với lời giải thích', async () => {
    stub({
      'GET /api/v1/health': () => json(200, HEALTH),
      'POST /api/v1/auth/login': () =>
        json(401, { code: 'DEVICE_UNKNOWN', message: 'Máy chính không nhận ra thiết bị này.' }),
    });
    useSession.setState({ deviceToken: 'd1', deviceName: 'Quầy 1' });
    mount({ mode: 'counter', store_id: 's1' });
    await userEvent.type(await screen.findByLabelText(t.login.username), 'thu_ngan');
    await userEvent.type(screen.getByLabelText(t.login.password), 'matkhau123');
    await userEvent.click(screen.getByRole('button', { name: t.login.submit }));
    expect(await screen.findByText(t.pair.unknown)).toBeTruthy();
    expect(screen.getByDisplayValue('Quầy 1')).toBeTruthy();
    expect(native.clearDeviceCredentials).toHaveBeenCalled();
  });

  it('khác phiên bản API → màn không tương thích theo hướng cập nhật', async () => {
    stub({
      'GET /api/v1/health': () => json(200, { ...HEALTH, api_version: '0', app_version: '0.0.9' }),
    });
    useSession.setState({ deviceToken: 'd1', sessionToken: 's' });
    mount({ mode: 'counter', store_id: 's1' });
    expect(await screen.findByText(t.incompatible.updateMain('0.0.9'))).toBeTruthy();
  });

  it('máy chính giữ nguyên luồng cũ (setup → login); thiết lập xong vỏ lưu token', async () => {
    let setUp = false;
    const calls = stub({
      'GET /api/v1/health': () =>
        json(
          200,
          setUp ? HEALTH : { ...HEALTH, setup_required: true, store_id: null, store_name: null },
        ),
      'POST /api/v1/setup': () => {
        setUp = true;
        return json(200, {
          device_id: 'main-1',
          device_token: 'tok-main',
          owner_user_id: 'u1',
          store_id: 's1',
        });
      },
    });
    mount({ mode: 'main', store_id: null });
    expect(await screen.findByText(t.setup.title)).toBeTruthy();
    await userEvent.type(screen.getByLabelText(t.setup.storeName), 'Tạp hoá Mẫu');
    await userEvent.type(screen.getByLabelText(t.setup.username), 'chu');
    await userEvent.type(screen.getByLabelText(t.setup.displayName), 'Chủ');
    await userEvent.type(screen.getByLabelText(t.setup.password), 'matkhau123');
    await userEvent.type(screen.getByLabelText(t.setup.passwordAgain), 'matkhau123');
    await userEvent.click(screen.getByRole('button', { name: t.setup.submit }));

    expect(await screen.findByRole('button', { name: t.login.submit })).toBeTruthy();
    expect(screen.getByText('Tạp hoá Mẫu')).toBeTruthy();
    expect(native.saveDeviceCredentials).toHaveBeenCalledWith('tok-main', 'main-1', 's1');
    expect(useSession.getState().deviceToken).toBe('tok-main');
    expect(calls.some((c) => c.path === '/api/v1/devices/pair')).toBe(false);
  });

  it('loadConnection nạp token của vỏ vào phiên khi khác (máy chính được cấp lại token)', async () => {
    useSession.setState({ deviceToken: 'cu', sessionToken: 's' });
    native.getConnection.mockResolvedValue({
      mode: 'main',
      base_url: 'http://127.0.0.1:47615',
      app_version: '0.1.0',
      device_token: 'moi',
      device_id: 'main-1',
      store_id: 's1',
    });
    await loadConnection();
    expect(useSession.getState().deviceToken).toBe('moi');

    // Vỏ chưa có token (trình duyệt dùng token seed): giữ token của phiên.
    native.getConnection.mockResolvedValue({
      mode: 'main',
      base_url: 'http://127.0.0.1:47615',
      app_version: '0.1.0',
      device_token: null,
    });
    await loadConnection();
    await waitFor(() => expect(useSession.getState().deviceToken).toBe('moi'));
  });
  it('ConnectionInfo.error MAIN_SUPERSEDED → SupersededScreen; Chuyển thành quầy phụ gọi demoteToCounter', async () => {
    stub({});
    useSession.setState({ deviceToken: 'tok-main', sessionToken: 's' });
    const superseded = {
      mode: 'main',
      base_url: 'http://127.0.0.1:47615',
      app_version: '0.1.0',
      error: 'MAIN_SUPERSEDED',
      error_url: 'http://192.168.1.20:47615',
    };
    native.getConnection.mockResolvedValue(superseded);
    native.demoteToCounter.mockImplementation(() => {
      native.getConnection.mockResolvedValue({ mode: null, base_url: null, app_version: '0.1.0' });
      return Promise.resolve({ mode: null, base_url: null, app_version: '0.1.0' });
    });
    render(
      <QueryClientProvider client={createQueryClient()}>
        <App />
      </QueryClientProvider>,
    );
    expect(await screen.findByText(t.superseded.title)).toBeTruthy();
    expect(screen.getByText(t.superseded.body('http://192.168.1.20:47615'))).toBeTruthy();

    await userEvent.click(screen.getByRole('button', { name: t.superseded.demote }));
    const confirm = await screen.findByRole('alertdialog', { name: t.superseded.demoteTitle });
    expect(native.demoteToCounter).not.toHaveBeenCalled();
    await userEvent.click(within(confirm).getByRole('button', { name: t.superseded.demote }));
    await waitFor(() => expect(native.demoteToCounter).toHaveBeenCalledOnce());
    // Về màn chọn chế độ; token của máy chính cũ bị bỏ.
    expect(await screen.findByText(t.mode.title)).toBeTruthy();
    expect(useSession.getState().deviceToken).toBeUndefined();
  });

  it('ANOTHER_MAIN_RUNNING: Thử lại mở lại máy chủ; chuyển thành quầy phụ của máy kia', async () => {
    stub({});
    native.getConnection.mockResolvedValue({
      mode: 'main',
      base_url: 'http://127.0.0.1:47615',
      app_version: '0.1.0',
      error: 'ANOTHER_MAIN_RUNNING',
      error_url: 'http://192.168.1.20:47615',
    });
    native.setMode.mockResolvedValue({});
    render(
      <QueryClientProvider client={createQueryClient()}>
        <App />
      </QueryClientProvider>,
    );
    expect(
      await screen.findByText(t.superseded.anotherBody('http://192.168.1.20:47615')),
    ).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: t.common.retry }));
    await waitFor(() => expect(native.setMode).toHaveBeenCalledWith('main'));

    await userEvent.click(screen.getByRole('button', { name: t.superseded.toCounter }));
    const confirm = await screen.findByRole('alertdialog', { name: t.superseded.toCounterTitle });
    await userEvent.click(within(confirm).getByRole('button', { name: t.superseded.toCounter }));
    await waitFor(() =>
      expect(native.setMode).toHaveBeenCalledWith('counter', 'http://192.168.1.20:47615'),
    );
  });

  it('rào kỷ nguyên: quầy phụ gặp máy kỷ nguyên thấp hơn → màn máy chính cũ; máy chính tự thấy bị thay → SupersededScreen', async () => {
    useSession.setState({ deviceToken: 'd1' });
    stub({ 'GET /api/v1/health': () => json(200, { ...HEALTH, status: 'ok', main_epoch: 3 }) });
    const a = mount({ mode: 'counter', store_id: 's1' });
    expect(await screen.findByRole('button', { name: t.login.submit })).toBeTruthy();
    // Kỷ nguyên của máy chính đang dùng được ghi nhớ.
    await waitFor(() => expect(useSession.getState().knownEpoch).toEqual({ s1: 3 }));
    a.unmount();

    stub({ 'GET /api/v1/health': () => json(200, { ...HEALTH, status: 'ok', main_epoch: 2 }) });
    const b = mount({ mode: 'counter', store_id: 's1' });
    expect(await screen.findByText(t.connect.staleTitle)).toBeTruthy();
    expect(screen.getByRole('button', { name: t.connect.changeAddress })).toBeTruthy();
    expect(screen.queryByRole('button', { name: t.login.submit })).toBeNull();
    expect(useSession.getState().knownEpoch).toEqual({ s1: 3 });
    b.unmount();

    stub({
      'GET /api/v1/health': () => json(200, { ...HEALTH, status: 'superseded', main_epoch: 1 }),
    });
    mount({ mode: 'main', store_id: 's1' });
    expect(await screen.findByText(t.superseded.title)).toBeTruthy();
  });
});
