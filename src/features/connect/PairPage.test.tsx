import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { usePairDraft } from '@/stores/pairDraft';
import { useSession } from '@/stores/session';
import { fakeScanner as fake } from '@/test/fakeScanner';
import { PairPage } from './PairPage';

vi.mock(
  '@tauri-apps/plugin-barcode-scanner',
  async () => (await import('@/test/fakeScanner')).fakeScanner,
);
vi.mock('@/lib/scanner/feedback', () => ({ scanFeedback: vi.fn() }));

const native = vi.hoisted(() => ({
  deviceHostname: vi.fn(() => Promise.resolve('QUAY-1')),
  saveDeviceCredentials: vi.fn(() => Promise.resolve()),
  forgetServer: vi.fn(() => Promise.resolve({ mode: null, base_url: null, app_version: 'x' })),
  canScanCamera: vi.fn(() => false),
}));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const PAIRED = {
  device_id: 'dev-2',
  device_token: 'tok-2',
  kind: 'counter',
  name: 'Quầy 1',
  replaced: false,
  store_id: 's1',
  store_name: 'Tạp hoá Mẫu',
};

function stubPair(res: () => Response) {
  const calls: { url: string; body: unknown; headers: Headers }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      calls.push({
        url: String(input),
        body: init?.body ? JSON.parse(String(init.body)) : undefined,
        headers: new Headers(init?.headers),
      });
      return Promise.resolve(res());
    }),
  );
  return calls;
}

function mount() {
  return render(
    <ApiProvider baseUrl="http://10.0.0.5:47615" mode="counter">
      <PairPage storeName="Tạp hoá Mẫu" serverUrl="http://10.0.0.5:47615" />
    </ApiProvider>,
  );
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  native.saveDeviceCredentials.mockClear();
  native.forgetServer.mockClear();
});
afterEach(() => vi.unstubAllGlobals());

describe('PairPage', () => {
  it('dán "482 913" thành 482913; Ghép nối gửi {code, name, kind:"counter"}; thành công gọi saveDeviceCredentials và setDevice', async () => {
    const calls = stubPair(() => json(200, PAIRED));
    mount();
    expect(screen.getByText('Ghép nối với Tạp hoá Mẫu')).toBeTruthy();
    const name = screen.getByLabelText(t.pair.name);
    await waitFor(() => expect((name as HTMLInputElement).value).toBe('QUAY-1'));
    await userEvent.clear(name);
    await userEvent.type(name, 'Quầy 1');

    const code = screen.getByLabelText(t.pair.code) as HTMLInputElement;
    fireEvent.change(code, { target: { value: '482 913' } });
    expect(code.value).toBe('482 913');
    await userEvent.click(screen.getByRole('button', { name: t.pair.submit }));

    await waitFor(() => expect(useSession.getState().deviceToken).toBe('tok-2'));
    expect(calls).toHaveLength(1);
    expect(calls[0]!.url).toBe('http://10.0.0.5:47615/api/v1/devices/pair');
    expect(calls[0]!.body).toEqual({ code: '482913', name: 'Quầy 1', kind: 'counter' });
    expect(calls[0]!.headers.get('X-Device-Token')).toBeNull();
    expect(native.saveDeviceCredentials).toHaveBeenCalledWith('tok-2', 'dev-2', 's1');
    expect(useSession.getState().deviceName).toBe('Quầy 1');
  });

  it('lỗi 400 hiện nguyên văn "mã đã hết hạn"; deviceRevoked hiện dòng thu hồi', async () => {
    stubPair(() =>
      json(400, {
        code: 'VALIDATION_FAILED',
        message: 'Dữ liệu không hợp lệ',
        details: { field: 'code', reason: 'mã đã hết hạn' },
      }),
    );
    useSession.setState({ deviceRevoked: true });
    mount();
    expect(screen.getByText(t.pair.revoked)).toBeTruthy();
    fireEvent.change(screen.getByLabelText(t.pair.code), { target: { value: '111111' } });
    await userEvent.click(screen.getByRole('button', { name: t.pair.submit }));
    expect(await screen.findByText('mã đã hết hạn')).toBeTruthy();
    expect(native.saveDeviceCredentials).not.toHaveBeenCalled();
    expect(useSession.getState().deviceToken).toBeUndefined();
  });

  it('sau khi bị thu hồi: tên mặc định là tên cũ của thiết bị, không phải tên máy', async () => {
    stubPair(() => json(200, PAIRED));
    useSession.getState().setDevice('tok-1', 'Quầy 2');
    useSession.getState().markDeviceRevoked();
    mount();
    expect(screen.getByText(t.pair.revoked)).toBeTruthy();
    const name = screen.getByLabelText(t.pair.name) as HTMLInputElement;
    expect(name.value).toBe('Quầy 2');
    // Tên máy (deviceHostname) không ghi đè tên đã nhớ.
    await new Promise((r) => setTimeout(r, 0));
    expect(name.value).toBe('Quầy 2');
  });

  it('máy chính không nhận ra token: hiện lời giải thích riêng', () => {
    stubPair(() => json(200, PAIRED));
    useSession.getState().setDevice('tok-1', 'Quầy 2');
    useSession.getState().markDeviceUnknown();
    mount();
    expect(screen.getByText(t.pair.unknown)).toBeTruthy();
    expect(screen.queryByText(t.pair.revoked)).toBeNull();
  });

  it('mã chưa đủ 6 số thì không gửi; Đổi máy chính gọi forgetServer', async () => {
    const calls = stubPair(() => json(200, PAIRED));
    mount();
    fireEvent.change(screen.getByLabelText(t.pair.code), { target: { value: '4829' } });
    await userEvent.click(screen.getByRole('button', { name: t.pair.submit }));
    expect(screen.getByText(t.pair.codeRequired)).toBeTruthy();
    expect(calls).toHaveLength(0);

    await userEvent.click(screen.getByRole('button', { name: t.connect.changeServer }));
    await waitFor(() => expect(native.forgetServer).toHaveBeenCalled());
  });
});

describe('PairPage (điện thoại)', () => {
  function mountMobile() {
    return render(
      <ApiProvider baseUrl="http://10.0.0.5:47615" mode="mobile">
        <PairPage storeName="Tạp hoá Mẫu" storeId="s1" serverUrl="http://10.0.0.5:47615" />
      </ApiProvider>,
    );
  }

  beforeEach(() => {
    fake.reset();
    usePairDraft.getState().clear();
    native.canScanCamera.mockReturnValue(false);
    native.deviceHostname.mockResolvedValue('Điện thoại');
  });
  afterEach(() => native.deviceHostname.mockResolvedValue('QUAY-1'));

  it('PairPage (mobile): mã điền sẵn từ pairDraft; gửi kind "mobile"; QR cửa hàng khác bị từ chối', async () => {
    const calls = stubPair(() => json(200, { ...PAIRED, kind: 'mobile', name: 'Điện thoại' }));
    usePairDraft.getState().set('482913', 's1');
    native.canScanCamera.mockReturnValue(true);
    mountMobile();
    const code = screen.getByLabelText(t.pair.code) as HTMLInputElement;
    expect(code.value).toBe('482 913');
    // Đã dùng: không còn trong bộ nhớ.
    expect(usePairDraft.getState().peek()).toBeNull();
    const name = screen.getByLabelText(t.pair.name) as HTMLInputElement;
    await waitFor(() => expect(name.value).toBe('Điện thoại'));

    // Quét lại QR của cửa hàng khác: từ chối, giữ mã cũ.
    await userEvent.click(screen.getByRole('button', { name: t.pair.scanQr }));
    await vi.waitFor(() => expect(fake.scanning).toBe(true));
    await act(async () =>
      fake.emit('posstudio://pair?v=1&s=khac&c=111111&u=http://10.0.0.5:47615'),
    );
    expect(await screen.findByText(t.mobileConnect.otherStore)).toBeTruthy();
    expect(code.value).toBe('482 913');

    // Dán chuỗi QR đúng cửa hàng vào ô mã: lấy mã mới.
    fireEvent.change(code, {
      target: { value: 'posstudio://pair?v=1&s=s1&c=654321&u=http://10.0.0.5:47615' },
    });
    expect(code.value).toBe('654 321');

    await userEvent.click(screen.getByRole('button', { name: t.pair.submit }));
    await waitFor(() => expect(useSession.getState().deviceToken).toBe('tok-2'));
    expect(calls[0]!.body).toEqual({ code: '654321', name: 'Điện thoại', kind: 'mobile' });
  });

  it('bản nháp của cửa hàng khác bị bỏ qua', () => {
    stubPair(() => json(200, PAIRED));
    usePairDraft.getState().set('482913', 'khac');
    mountMobile();
    expect((screen.getByLabelText(t.pair.code) as HTMLInputElement).value).toBe('');
    // Trình duyệt: không có nút quét.
    expect(screen.queryByRole('button', { name: t.pair.scanQr })).toBeNull();
  });
});
