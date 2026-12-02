import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { ChangeAddressDialog } from './ChangeAddressDialog';
import { deviceProof } from './verifyServer';

const TOKEN = 'tok-quay-1';
const CONN = {
  mode: 'counter',
  base_url: 'http://192.168.1.10:47615',
  app_version: '0.1.0',
  device_id: 'q1',
  device_token: TOKEN,
  store_id: 's1',
};

const native = vi.hoisted(() => ({
  getConnection: vi.fn(),
  setMode: vi.fn(),
  canScanCamera: vi.fn(() => false),
}));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

/** Máy ở `http://host`: `/health` theo `health`, `devices/prove` ký bằng `token`. */
function fakeLan(hosts: Record<string, { store_id: string; main_epoch?: number; token: string }>) {
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input));
      const h = hosts[url.host];
      if (!h) throw new TypeError('Failed to fetch');
      if (url.pathname === '/api/v1/health') {
        return json(200, {
          api_version: '1',
          app_version: '0.1.0',
          setup_required: false,
          status: 'ok',
          store_id: h.store_id,
          store_name: 'Tạp hoá Mẫu',
          main_epoch: h.main_epoch ?? 2,
        });
      }
      if (url.pathname === '/api/v1/devices/prove') {
        const b = JSON.parse(String(init?.body)) as { device_id: string; nonce: string };
        return json(200, { proof: await deviceProof(h.token, b.device_id, b.nonce, url.host) });
      }
      return json(404, { code: 'NOT_FOUND', message: 'x' });
    }),
  );
}

function mount(onClose = vi.fn()) {
  const root = new QueryClient();
  const invalidate = vi.spyOn(root, 'invalidateQueries');
  render(
    <QueryClientProvider client={root}>
      <ApiProvider baseUrl={CONN.base_url} mode="counter">
        <ChangeAddressDialog onClose={onClose} />
      </ApiProvider>
    </QueryClientProvider>,
  );
  return { onClose, invalidate };
}

async function submit(addr: string) {
  const input = screen.getByLabelText(t.connect.changeAddressLabel);
  await userEvent.clear(input);
  await userEvent.type(input, addr);
  await userEvent.click(screen.getByRole('button', { name: t.connect.changeAddressSubmit }));
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  native.getConnection.mockResolvedValue(CONN);
  native.setMode.mockReset();
  native.setMode.mockImplementation((mode: string, url: string) =>
    Promise.resolve({ ...CONN, mode, base_url: url }),
  );
});
afterEach(() => vi.unstubAllGlobals());

describe('ChangeAddressDialog', () => {
  it('máy cùng cửa hàng, chứng minh được → setMode giữ token và nối lại; khác store_id → lỗi; proof sai → lỗi giả mạo', async () => {
    fakeLan({
      '192.168.1.30:47615': { store_id: 'khac', token: TOKEN },
      '192.168.1.66:47615': { store_id: 's1', token: 'token-khac' },
      '192.168.1.20:47615': { store_id: 's1', token: TOKEN, main_epoch: 2 },
    });
    const { onClose, invalidate } = mount();

    await submit('192.168.1.30');
    expect(await screen.findByText(t.connect.changeAddressOtherStore)).toBeTruthy();
    await submit('192.168.1.66');
    expect(await screen.findByText(t.connect.changeAddressSpoof)).toBeTruthy();
    expect(native.setMode).not.toHaveBeenCalled();

    await submit('192.168.1.20');
    await waitFor(() =>
      expect(native.setMode).toHaveBeenCalledWith('counter', 'http://192.168.1.20:47615'),
    );
    expect(onClose).toHaveBeenCalled();
    expect(invalidate).toHaveBeenCalledWith({ queryKey: ['connection'] });
    // Token thiết bị không bị bỏ (không ghép nối lại); kỷ nguyên mới được ghi nhớ.
    expect(useSession.getState().knownEpoch).toEqual({ s1: 2 });
  });

  it('máy chính cũ (kỷ nguyên thấp hơn đã thấy) bị từ chối; QR của cửa hàng khác bị từ chối', async () => {
    useSession.getState().noteEpoch('s1', 3);
    fakeLan({ '192.168.1.20:47615': { store_id: 's1', token: TOKEN, main_epoch: 2 } });
    mount();
    await submit('192.168.1.20');
    expect(await screen.findByText(t.connect.staleServer)).toBeTruthy();

    await submit('posstudio://pair?v=1&s=khac&c=482913&u=http://192.168.1.20:47615');
    expect(await screen.findByText(t.connect.changeAddressOtherStore)).toBeTruthy();
    expect(native.setMode).not.toHaveBeenCalled();
  });

  it('điện thoại dán / quét QR của máy chính mới: thử các địa chỉ trong QR, giữ chế độ mobile', async () => {
    native.getConnection.mockResolvedValue({ ...CONN, mode: 'mobile' });
    fakeLan({ '10.0.0.7:47615': { store_id: 's1', token: TOKEN } });
    mount();
    await submit(
      'posstudio://pair?v=1&s=s1&c=482913&u=http://10.9.9.9:47615&u=http://10.0.0.7:47615',
    );
    await waitFor(() =>
      expect(native.setMode).toHaveBeenCalledWith('mobile', 'http://10.0.0.7:47615'),
    );
  });
});
