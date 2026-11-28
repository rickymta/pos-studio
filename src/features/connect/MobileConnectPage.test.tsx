import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { vi as t } from '@/locales/vi';
import { usePairDraft } from '@/stores/pairDraft';
import { useSession } from '@/stores/session';
import { fakeScanner as fake } from '@/test/fakeScanner';
import { checkServer } from './checkServer';
import { MobileConnectPage } from './MobileConnectPage';

vi.mock(
  '@tauri-apps/plugin-barcode-scanner',
  async () => (await import('@/test/fakeScanner')).fakeScanner,
);
vi.mock('@/lib/scanner/feedback', () => ({ scanFeedback: vi.fn() }));

const native = vi.hoisted(() => ({
  canScanCamera: vi.fn(() => false),
  setMode: vi.fn((mode: string, url?: string) =>
    Promise.resolve({ mode, base_url: url ?? null, app_version: 'x' }),
  ),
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

/** `fetch` giả theo host: không có trong `hosts` thì lỗi mạng (không tới được). */
function stubHosts(hosts: Record<string, () => Response>) {
  const asked: string[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL) => {
      const u = new URL(String(input));
      asked.push(u.host);
      const r = hosts[u.host];
      return r ? Promise.resolve(r()) : Promise.reject(new TypeError('Failed to fetch'));
    }),
  );
  return asked;
}

const QR = 'posstudio://pair?v=1&s=s1&c=482913&u=http://192.168.1.10:47615&u=http://10.0.0.5:47615';

function manual(text: string) {
  fireEvent.change(screen.getByRole('textbox', { name: t.mobileConnect.manualLabel }), {
    target: { value: text },
  });
  fireEvent.click(screen.getByRole('button', { name: t.mobileConnect.connect }));
}

beforeEach(() => {
  fake.reset();
  usePairDraft.getState().clear();
  useSession.setState(useSession.getInitialState(), true);
  native.setMode.mockClear();
  native.canScanCamera.mockReturnValue(false);
});
afterEach(() => vi.unstubAllGlobals());

describe('MobileConnectPage', () => {
  it('MobileConnectPage: QR hợp lệ → thử url đầu (không tới) rồi url hai (ok, đúng store) → setMode("mobile", url hai), pairDraft có mã', async () => {
    native.canScanCamera.mockReturnValue(true);
    const asked = stubHosts({ '10.0.0.5:47615': () => json(200, HEALTH) });
    useSession.setState({ deviceToken: 'cu' });
    const onDone = vi.fn();
    render(<MobileConnectPage onDone={onDone} />);

    fireEvent.click(screen.getByRole('button', { name: t.mobileConnect.scanQr }));
    await vi.waitFor(() => expect(fake.scanning).toBe(true));
    await act(async () => fake.emit(QR));

    await waitFor(() => expect(onDone).toHaveBeenCalledOnce());
    expect(asked).toEqual(['192.168.1.10:47615', '10.0.0.5:47615']);
    expect(native.setMode).toHaveBeenCalledWith('mobile', 'http://10.0.0.5:47615');
    expect(usePairDraft.getState().peek()).toEqual({ code: '482913', storeId: 's1' });
    // Token cũ trong bộ nhớ bị bỏ: điện thoại phải ghép nối.
    expect(useSession.getState().deviceToken).toBeUndefined();
    // Lớp phủ camera đã đóng.
    expect(document.querySelector('[data-scan-overlay]')).toBeNull();
  });

  it('MobileConnectPage: health store_id khác QR → "Mã QR của cửa hàng khác", không setMode', async () => {
    stubHosts({ '192.168.1.10:47615': () => json(200, { ...HEALTH, store_id: 'khac' }) });
    const onDone = vi.fn();
    render(<MobileConnectPage onDone={onDone} />);
    manual(QR);
    expect(await screen.findByText(t.mobileConnect.otherStore)).toBeTruthy();
    expect(native.setMode).not.toHaveBeenCalled();
    expect(onDone).not.toHaveBeenCalled();
    expect(usePairDraft.getState().peek()).toBeNull();
  });

  it('địa chỉ đầu tới được nhưng không đúng (cửa hàng khác / chưa thiết lập) → thử tiếp các địa chỉ còn lại', async () => {
    const qr3 = `${QR}&u=http://172.16.0.9:47615`;
    const asked = stubHosts({
      '192.168.1.10:47615': () => json(200, { ...HEALTH, store_id: 'khac' }),
      '10.0.0.5:47615': () => json(200, { ...HEALTH, setup_required: true, store_id: null }),
      '172.16.0.9:47615': () => json(200, HEALTH),
    });
    const onDone = vi.fn();
    const view = render(<MobileConnectPage onDone={onDone} />);
    manual(qr3);
    await waitFor(() => expect(onDone).toHaveBeenCalledOnce());
    expect(asked).toEqual(['192.168.1.10:47615', '10.0.0.5:47615', '172.16.0.9:47615']);
    expect(native.setMode).toHaveBeenCalledWith('mobile', 'http://172.16.0.9:47615');
    view.unmount();

    // Không địa chỉ nào đúng: thử hết rồi mới báo lỗi liên quan nhất (cửa hàng khác > chưa
    // thiết lập > không tới được), không dừng ở địa chỉ đầu.
    native.setMode.mockClear();
    const asked2 = stubHosts({
      '192.168.1.10:47615': () => json(200, { ...HEALTH, setup_required: true, store_id: null }),
      '10.0.0.5:47615': () => json(200, { ...HEALTH, store_id: 'khac' }),
    });
    render(<MobileConnectPage onDone={vi.fn()} />);
    manual(qr3);
    expect(await screen.findByText(t.mobileConnect.otherStore)).toBeTruthy();
    expect(asked2).toEqual(['192.168.1.10:47615', '10.0.0.5:47615', '172.16.0.9:47615']);
    expect(native.setMode).not.toHaveBeenCalled();
  });

  it('MobileConnectPage: dán chuỗi posstudio://… vào ô nhập tay chạy như quét QR; IP trơn → setMode mobile', async () => {
    // Trình duyệt: không có nút camera, ô nhập tay nhận chuỗi QR.
    const asked = stubHosts({ '192.168.1.10:47615': () => json(200, HEALTH) });
    const onDone = vi.fn();
    const view = render(<MobileConnectPage onDone={onDone} />);
    expect(screen.queryByRole('button', { name: t.mobileConnect.scanQr })).toBeNull();
    manual(QR);
    await waitFor(() => expect(onDone).toHaveBeenCalledOnce());
    expect(asked).toEqual(['192.168.1.10:47615']);
    expect(native.setMode).toHaveBeenLastCalledWith('mobile', 'http://192.168.1.10:47615');
    expect(usePairDraft.getState().peek()?.code).toBe('482913');
    view.unmount();

    // IP trơn: thêm cổng mặc định, không có mã ghép nối.
    usePairDraft.getState().clear();
    const onDone2 = vi.fn();
    render(<MobileConnectPage onDone={onDone2} />);
    manual('192.168.1.10');
    await waitFor(() => expect(onDone2).toHaveBeenCalledOnce());
    expect(native.setMode).toHaveBeenLastCalledWith('mobile', 'http://192.168.1.10:47615');
    expect(usePairDraft.getState().peek()).toBeNull();
  });

  it('không địa chỉ nào tới được → báo cùng mạng Wi-Fi; QR lạ / địa chỉ sai bị từ chối', async () => {
    stubHosts({});
    render(<MobileConnectPage onDone={vi.fn()} />);
    manual(QR);
    expect(await screen.findByText(t.mobileConnect.unreachable)).toBeTruthy();
    manual(QR.replace('v=1', 'v=2'));
    expect(await screen.findByText(t.mobileConnect.badQr)).toBeTruthy();
    manual('http://[::1]junk');
    expect(await screen.findByText(t.connect.invalidUrl)).toBeTruthy();
    expect(native.setMode).not.toHaveBeenCalled();
  });

  it('lệch phiên bản API → IncompatiblePage', async () => {
    stubHosts({ '192.168.1.10:47615': () => json(200, { ...HEALTH, api_version: '2' }) });
    render(<MobileConnectPage onDone={vi.fn()} />);
    manual('192.168.1.10');
    expect(await screen.findByText(t.incompatible.title)).toBeTruthy();
    expect(native.setMode).not.toHaveBeenCalled();
  });
});

describe('checkServer', () => {
  it('quá timeoutMs thì coi như không tới được', async () => {
    vi.useFakeTimers();
    try {
      vi.stubGlobal(
        'fetch',
        vi.fn(() => new Promise<Response>(() => {})),
      );
      const r = checkServer('http://192.168.1.10:47615', { timeoutMs: 3000 });
      await vi.advanceTimersByTimeAsync(3000);
      await expect(r).resolves.toEqual({ kind: 'unreachable' });
    } finally {
      vi.useRealTimers();
    }
  });
});
