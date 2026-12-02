import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { DevicesPage } from './DevicesPage';
import type { Device } from './devicesModel';

const d = t.devices;
const NOW = new Date('2026-11-28T08:00:00.000Z').getTime();

function json(status: number, body: unknown) {
  return new Response(status === 204 ? null : JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function device(over: Partial<Device>): Device {
  return {
    id: 'x',
    name: 'x',
    kind: 'counter',
    is_current: false,
    is_standby: false,
    online: false,
    created_at: '2026-11-27T01:00:00.000Z',
    paired_at: '2026-11-27T01:00:00.000Z',
    app_version: '0.1.0',
    last_ip: null,
    last_seen_at: null,
    revoked_at: null,
    ...over,
  };
}

const MAIN = device({
  id: 'main',
  name: 'Quầy thu chính',
  kind: 'main',
  is_current: true,
  online: true,
});
const Q1 = device({
  id: 'q1',
  name: 'Quầy 1',
  online: true,
  last_ip: '192.168.1.21',
  app_version: '0.0.9',
});
const Q2 = device({
  id: 'q2',
  name: 'Quầy 2',
  last_seen_at: new Date(NOW - 5 * 60_000).toISOString(),
});
const OLD = device({ id: 'q3', name: 'Quầy cũ', revoked_at: '2026-11-27T09:00:00.000Z' });
const PHONE = device({ id: 'p1', name: 'Điện thoại kho', kind: 'mobile' });

const QR_PAYLOAD = 'posstudio://pair?v=1&s=s1&c=482913&u=http://192.168.1.10:47615';
const QR_SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><rect/></svg>';

interface Call {
  method: string;
  path: string;
  body?: unknown;
}

function fakeApi(opts: { holdCode?: Promise<void> } = {}) {
  const state: { devices: Device[]; standby: string | null } = {
    devices: [MAIN, Q1, Q2, OLD, PHONE],
    standby: null,
  };
  const calls: Call[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const path = new URL(String(input)).pathname;
      const method = init?.method ?? 'GET';
      const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
      calls.push({ method, path, body });
      if (path === '/api/v1/health')
        return Promise.resolve(
          json(200, { api_version: '1', app_version: '0.1.0', setup_required: false }),
        );
      if (path === '/api/v1/devices') return Promise.resolve(json(200, state.devices));
      if (path === '/api/v1/devices/pairing-codes' && method === 'POST')
        return (opts.holdCode ?? Promise.resolve()).then(() =>
          json(200, {
            code: '482913',
            expires_at: new Date(Date.now() + 300_000).toISOString(),
            addresses: ['192.168.1.10:47615'],
            qr_payload: QR_PAYLOAD,
            qr_svg: QR_SVG,
            replace_device_id: (body as { replace_device_id?: string | null }).replace_device_id,
          }),
        );
      if (path === '/api/v1/devices/pairing-codes/current') return Promise.resolve(json(204, null));
      const revoke = /^\/api\/v1\/devices\/([^/]+)\/revoke$/.exec(path);
      if (revoke && method === 'POST') {
        state.devices = state.devices.map((x) =>
          x.id === revoke[1] ? { ...x, online: false, revoked_at: new Date().toISOString() } : x,
        );
        return Promise.resolve(
          json(
            200,
            state.devices.find((x) => x.id === revoke[1]),
          ),
        );
      }
      if (path === '/api/v1/replica/standby') {
        state.standby = method === 'PUT' ? (body as { device_id: string }).device_id : null;
        state.devices = state.devices.map((x) => ({ ...x, is_standby: x.id === state.standby }));
        return Promise.resolve(method === 'PUT' ? json(200, {}) : json(204, null));
      }
      if (path === '/api/v1/replica/status') {
        const sb = state.devices.find((x) => x.id === state.standby);
        return Promise.resolve(
          json(200, {
            standby: sb && {
              device_id: sb.id,
              name: sb.name,
              state: 'lagging',
              connected: true,
              acked_seq: 90,
              head_seq: 102,
              lag_rows: 12,
              lag_seconds: 75,
              since: '2026-11-28T07:00:00.000Z',
              last_ack_at: '2026-11-28T07:58:45.000Z',
            },
            conflict: null,
          }),
        );
      }
      return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
    }),
  );
  return { calls, state };
}

function renderPage(permissions = ['system.devices']) {
  useSession.setState({ permissions, sessionToken: 's' });
  return render(
    <ApiProvider baseUrl="http://x">
      <DevicesPage />
    </ApiProvider>,
  );
}

const row = (name: string) => within(screen.getByRole('table')).getByText(name).closest('tr')!;

beforeEach(() => {
  // Chỉ giả đồng hồ và setInterval (đếm ngược, hỏi lại danh sách); setTimeout thật cho
  // testing-library và TanStack Query.
  vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] });
  vi.setSystemTime(NOW);
  useSession.setState(useSession.getInitialState(), true);
  useToasts.setState({ items: [] });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('DevicesPage', () => {
  it('máy chính không có nút Thu hồi; thiết bị đang dùng không có nút Thu hồi; quầy online hiện "Đang kết nối"', async () => {
    fakeApi();
    renderPage();
    await screen.findByText('Quầy 1');

    const main = within(row('Quầy thu chính'));
    expect(main.getByText(d.current)).toBeTruthy();
    expect(main.getByText(d.kinds.main)).toBeTruthy();
    expect(main.queryByRole('button', { name: d.revoke })).toBeNull();
    expect(main.queryByRole('button', { name: d.repair })).toBeNull();

    const q1 = within(row('Quầy 1'));
    expect(q1.getByText(d.online)).toBeTruthy();
    expect(q1.getByText(d.kinds.counter)).toBeTruthy();
    expect(q1.getByText('192.168.1.21')).toBeTruthy();
    // Bản ứng dụng khác máy chính → tô đỏ.
    expect(q1.getByText('0.0.9').className).toContain('text-red-600');
    expect(q1.getByRole('button', { name: d.revoke })).toBeTruthy();

    expect(within(row('Quầy 2')).getByText(d.lastSeen(d.minutesAgo(5)))).toBeTruthy();
    const old = within(row('Quầy cũ'));
    expect(old.getByText(/^Đã thu hồi/)).toBeTruthy();
    expect(old.queryByRole('button', { name: d.revoke })).toBeNull();
    expect(old.getByRole('button', { name: d.repair })).toBeTruthy();
  });

  it('Thu hồi phải xác nhận rồi gửi POST /devices/{id}/revoke', async () => {
    const { calls } = fakeApi();
    renderPage();
    await screen.findByText('Quầy 1');
    const user = userEvent.setup();

    await user.click(within(row('Quầy 1')).getByRole('button', { name: d.revoke }));
    const confirm = await screen.findByRole('alertdialog', { name: d.revokeTitle('Quầy 1') });
    expect(within(confirm).getByText(d.revokeConfirm)).toBeTruthy();
    expect(calls.some((c) => c.path.endsWith('/revoke'))).toBe(false);
    await user.click(within(confirm).getByRole('button', { name: d.revoke }));

    await waitFor(() =>
      expect(calls.filter((c) => c.method === 'POST' && c.path.endsWith('/revoke'))).toEqual([
        { method: 'POST', path: '/api/v1/devices/q1/revoke', body: undefined },
      ]),
    );
    expect(await within(row('Quầy 1')).findByText(/^Đã thu hồi/)).toBeTruthy();
    expect(useToasts.getState().items.map((i) => i.message)).toContain(d.revokedToast);
  });

  it('AddDeviceDialog: hiện "482 913", đếm ngược 04:59 sau 1 giây (fake timers), hết hạn hiện Tạo mã mới; thiết bị mới xuất hiện → đóng và toast', async () => {
    const { calls, state } = fakeApi();
    renderPage();
    await screen.findByText('Quầy 1');
    const user = userEvent.setup();

    await user.click(screen.getByRole('button', { name: d.add }));
    const dialog = await screen.findByRole('dialog', { name: d.addTitle });
    expect(await within(dialog).findByText('482 913')).toBeTruthy();
    expect(within(dialog).getByText('192.168.1.10:47615')).toBeTruthy();
    expect(within(dialog).getByText(d.expiresIn('05:00'))).toBeTruthy();
    act(() => vi.advanceTimersByTime(1000));
    expect(within(dialog).getByText(d.expiresIn('04:59'))).toBeTruthy();

    act(() => vi.advanceTimersByTime(300_000));
    expect(within(dialog).getByText(d.expired)).toBeTruthy();
    await user.click(within(dialog).getByRole('button', { name: d.newCode }));
    expect(await within(dialog).findByText(d.expiresIn('05:00'))).toBeTruthy();
    const issued = calls.filter((c) => c.path === '/api/v1/devices/pairing-codes');
    expect(issued).toHaveLength(2);
    expect(issued[0]!.body).toEqual({ replace_device_id: null });

    // Quầy mới ghép nối xong: danh sách được làm mới (sự kiện hoặc hỏi lại định kỳ).
    state.devices = [...state.devices, device({ id: 'q9', name: 'Quầy 3', online: true })];
    act(() => vi.advanceTimersByTime(3000));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(useToasts.getState().items.map((i) => i.message)).toContain(d.pairedToast('Quầy 3'));
    // Mã đã dùng: không gọi huỷ mã.
    expect(calls.some((c) => c.method === 'DELETE')).toBe(false);
  });

  it('AddDeviceDialog: hiện ảnh QR từ qr_svg cạnh mã 6 số; mã hết hạn thì ẩn QR cùng mã', async () => {
    fakeApi();
    renderPage();
    await screen.findByText('Quầy 1');
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: d.add }));
    const dialog = await screen.findByRole('dialog', { name: d.addTitle });
    await within(dialog).findByText('482 913');
    const img = within(dialog).getByRole('img', { name: d.qrAlt }) as HTMLImageElement;
    expect(img.getAttribute('src')).toBe(
      `data:image/svg+xml;charset=utf-8,${encodeURIComponent(QR_SVG)}`,
    );
    expect(within(dialog).getByText(d.qrHint)).toBeTruthy();
    // Chuỗi QR (có mã ghép nối) không hiện ra dạng chữ.
    expect(dialog.textContent).not.toContain('posstudio://');

    act(() => vi.advanceTimersByTime(300_000));
    expect(within(dialog).getByText(d.expired)).toBeTruthy();
    expect(within(dialog).queryByRole('img', { name: d.qrAlt })).toBeNull();
    expect(within(dialog).queryByText(d.qrHint)).toBeNull();
  });

  it('AddDeviceDialog: Ghép lại gửi replace_device_id; đóng hộp huỷ mã', async () => {
    const { calls } = fakeApi();
    renderPage();
    await screen.findByText('Quầy 1');
    const user = userEvent.setup();

    await user.click(within(row('Quầy cũ')).getByRole('button', { name: d.repair }));
    const dialog = await screen.findByRole('dialog', { name: d.repairTitle('Quầy cũ') });
    await within(dialog).findByText('482 913');
    expect(calls.find((c) => c.path === '/api/v1/devices/pairing-codes')!.body).toEqual({
      replace_device_id: 'q3',
    });

    const closes = within(dialog).getAllByRole('button', { name: t.catalog.common.close });
    await user.click(closes[closes.length - 1]!);
    await waitFor(() =>
      expect(calls.filter((c) => c.method === 'DELETE').map((c) => c.path)).toEqual([
        '/api/v1/devices/pairing-codes/current',
      ]),
    );
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('Ghép lại thiết bị chưa thu hồi phải xác nhận (máy cũ bị ngắt) trước khi tạo mã', async () => {
    const { calls } = fakeApi();
    renderPage();
    await screen.findByText('Quầy 1');
    const user = userEvent.setup();

    await user.click(within(row('Quầy 1')).getByRole('button', { name: d.repair }));
    let confirm = await screen.findByRole('alertdialog', { name: d.repairActiveTitle('Quầy 1') });
    expect(within(confirm).getByText(d.repairActiveConfirm)).toBeTruthy();
    await user.click(within(confirm).getByRole('button', { name: t.common.cancel }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(calls.some((c) => c.path === '/api/v1/devices/pairing-codes')).toBe(false);

    await user.click(within(row('Quầy 1')).getByRole('button', { name: d.repair }));
    confirm = await screen.findByRole('alertdialog', { name: d.repairActiveTitle('Quầy 1') });
    await user.click(within(confirm).getByRole('button', { name: d.repairActiveSubmit }));
    const dialog = await screen.findByRole('dialog', { name: d.repairTitle('Quầy 1') });
    await within(dialog).findByText('482 913');
    expect(calls.find((c) => c.path === '/api/v1/devices/pairing-codes')!.body).toEqual({
      replace_device_id: 'q1',
    });
  });

  it('AddDeviceDialog: đóng trước khi máy chính trả mã thì mã đó vẫn bị huỷ (sau khi trả)', async () => {
    let release!: () => void;
    const holdCode = new Promise<void>((r) => {
      release = r;
    });
    const { calls } = fakeApi({ holdCode });
    renderPage();
    await screen.findByText('Quầy 1');
    const user = userEvent.setup();

    await user.click(screen.getByRole('button', { name: d.add }));
    const dialog = await screen.findByRole('dialog', { name: d.addTitle });
    expect(within(dialog).getByText(d.creating)).toBeTruthy();
    const closes = within(dialog).getAllByRole('button', { name: t.catalog.common.close });
    await user.click(closes[closes.length - 1]!);
    expect(screen.queryByRole('dialog')).toBeNull();
    // Chưa trả mã: huỷ phải chờ sau request cấp mã (tuần tự).
    expect(calls.some((c) => c.method === 'DELETE')).toBe(false);
    await act(async () => release());
    await waitFor(() =>
      expect(calls.filter((c) => c.method === 'DELETE').map((c) => c.path)).toEqual([
        '/api/v1/devices/pairing-codes/current',
      ]),
    );
    // Thứ tự trên máy chính: cấp đúng một mã rồi huỷ.
    const order = calls
      .filter((c) => c.path.startsWith('/api/v1/devices/pairing-codes'))
      .map((c) => c.method);
    expect(order).toEqual(['POST', 'DELETE']);
  });
  it('Đặt làm máy dự phòng chỉ cho quầy phụ desktop; nhãn Máy dự phòng; thẻ trạng thái hiện độ trễ', async () => {
    const { calls } = fakeApi();
    // Không có system.backup: không có nút, không có thẻ, không hỏi /replica/status.
    const a = renderPage();
    await screen.findByText('Quầy 1');
    expect(screen.queryByRole('button', { name: d.makeStandby })).toBeNull();
    expect(screen.queryByRole('region', { name: t.standby.cardTitle })).toBeNull();
    expect(calls.some((c) => c.path === '/api/v1/replica/status')).toBe(false);
    a.unmount();

    renderPage(['system.devices', 'system.backup']);
    await screen.findByText('Quầy 1');
    const card = await screen.findByRole('region', { name: t.standby.cardTitle });
    expect(await within(card).findByText(t.standby.none)).toBeTruthy();
    // Chỉ quầy phụ chưa thu hồi: không phải máy chính, điện thoại, quầy đã thu hồi.
    expect(within(row('Quầy thu chính')).queryByRole('button', { name: d.makeStandby })).toBeNull();
    expect(within(row('Điện thoại kho')).queryByRole('button', { name: d.makeStandby })).toBeNull();
    expect(within(row('Quầy cũ')).queryByRole('button', { name: d.makeStandby })).toBeNull();
    expect(within(row('Quầy 2')).getByRole('button', { name: d.makeStandby })).toBeTruthy();

    const user = userEvent.setup();
    await user.click(within(row('Quầy 1')).getByRole('button', { name: d.makeStandby }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === 'PUT')).toEqual({
        method: 'PUT',
        path: '/api/v1/replica/standby',
        body: { device_id: 'q1' },
      }),
    );
    expect(await within(row('Quầy 1')).findByText(d.standbyBadge)).toBeTruthy();
    expect(within(row('Quầy 1')).getByRole('button', { name: d.unmakeStandby })).toBeTruthy();
    expect(await within(card).findByText('12 thay đổi chưa sao, chậm 1 phút')).toBeTruthy();
    expect(within(card).getByText(t.standby.mainStates.lagging)).toBeTruthy();
    expect(useToasts.getState().items.map((i) => i.message)).toContain(d.standbySet('Quầy 1'));

    await user.click(within(row('Quầy 1')).getByRole('button', { name: d.unmakeStandby }));
    await waitFor(() => expect(calls.some((c) => c.method === 'DELETE')).toBe(true));
    expect(await within(card).findByText(t.standby.none)).toBeTruthy();
  });
});
