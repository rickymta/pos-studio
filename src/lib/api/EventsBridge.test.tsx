import { useQuery, useQueryClient } from '@tanstack/react-query';
import type { QueryClient } from '@tanstack/react-query';
import { act, render, screen } from '@testing-library/react';
import { useEffect } from 'react';
import { useConnection } from '@/stores/connection';
import { useSession } from '@/stores/session';
import { FakeWebSocket } from '@/test/FakeWebSocket';
import { EventsBridge, FLUSH_MS } from './EventsBridge';
import { ApiProvider } from './hooks';

const native = vi.hoisted(() => ({
  clearDeviceCredentials: vi.fn(() => Promise.resolve()),
  rediscoverServer: vi.fn(() =>
    Promise.resolve({ mode: 'counter', base_url: 'http://10.0.0.9:47615', app_version: '0.1.0' }),
  ),
  canDiscover: vi.fn(() => false),
  canStandby: vi.fn(() => false),
  standbyRefresh: vi.fn(() => Promise.resolve()),
}));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

const READY = { kind: 'ready', device_id: 'dev-1', seq: 1, server_app_version: '0.1.0' };
const ev = (kind: string, ids: string[] = []) => ({
  kind,
  ids,
  seq: 2,
  at: '2026-11-28T00:00:00Z',
  truncated: false,
});

let qc: QueryClient;
const setQc = (c: QueryClient) => {
  qc = c;
};
function Probe() {
  const client = useQueryClient();
  useEffect(() => setQc(client), [client]);
  return null;
}

function mount(mode: 'main' | 'counter' | 'mobile' = 'main') {
  return render(
    <ApiProvider baseUrl="http://x:47615" mode={mode}>
      <Probe />
      <EventsBridge WebSocketImpl={FakeWebSocket.impl} />
      <p>nội dung</p>
    </ApiProvider>,
  );
}

function online() {
  const ws = FakeWebSocket.last();
  act(() => {
    ws.open();
    ws.receive(READY);
  });
  return ws;
}

beforeEach(() => {
  FakeWebSocket.reset();
  vi.useFakeTimers();
  useSession.setState(useSession.getInitialState(), true);
  useSession.setState({ deviceToken: 'd1', sessionToken: 's1' });
  useConnection.getState().reset();
  native.clearDeviceCredentials.mockClear();
  native.rediscoverServer.mockClear();
  native.canDiscover.mockReturnValue(false);
  native.canStandby.mockReturnValue(false);
  native.standbyRefresh.mockClear();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('EventsBridge', () => {
  it('nối tới wsUrl của máy chính, gửi token hiện tại; trạng thái kết nối theo kênh', () => {
    const view = mount();
    const ws = FakeWebSocket.last();
    expect(ws.url).toBe('ws://x:47615/api/v1/events?api_version=1');
    expect(useConnection.getState().status).toBe('connecting');
    online();
    expect(ws.sentJson()[0]).toMatchObject({
      type: 'hello',
      device_token: 'd1',
      session_token: 's1',
    });
    expect(useConnection.getState().status).toBe('online');
    act(() => ws.serverClose(1006));
    expect(useConnection.getState()).toMatchObject({ status: 'offline', reason: 'lost' });
    view.unmount();
    expect(useConnection.getState().status).toBe('connecting');
  });

  it('EventsBridge gộp 3 sự kiện trong 150 ms thành một lượt invalidate; resync → invalidate toàn bộ', () => {
    mount();
    const ws = online();
    const spy = vi.spyOn(qc, 'invalidateQueries');
    act(() => {
      ws.receive(ev('stock.changed', ['p1']));
      ws.receive(ev('invoice.changed', ['i1']));
      ws.receive(ev('stock.changed', ['p2']));
    });
    vi.advanceTimersByTime(FLUSH_MS - 1);
    expect(spy).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    const keys = spy.mock.calls.map((c) => (c[0] as { queryKey: string[] }).queryKey[0]);
    expect(new Set(keys).size).toBe(keys.length);
    expect(keys).toEqual(expect.arrayContaining(['stock', 'stock-lots', 'invoices', 'invoice']));

    // Tin điều khiển không làm mới gì.
    spy.mockClear();
    act(() => ws.receive({ kind: 'heartbeat', ids: [], seq: 2, at: '', truncated: false }));
    vi.advanceTimersByTime(FLUSH_MS);
    expect(spy).not.toHaveBeenCalled();

    // Mất rồi nối lại: lần ready thứ hai → resync → làm mới toàn bộ.
    act(() => ws.serverClose(1006));
    act(() => vi.advanceTimersByTime(500));
    online();
    vi.advanceTimersByTime(FLUSH_MS);
    // Hai lượt theo predicate: query thường tải lại, báo cáo chỉ đánh dấu cũ (T13).
    const all = spy.mock.calls.map((c) => c[0] as { predicate?: unknown; refetchType?: string });
    expect(all.filter((f) => typeof f.predicate === 'function').map((f) => f.refetchType)).toEqual([
      undefined,
      'none',
    ]);
  });

  it('session.revoked / 4401 → xoá phiên, giữ token thiết bị', () => {
    mount();
    const ws = online();
    act(() => {
      ws.receive(ev('session.revoked'));
      ws.serverClose(4401);
    });
    expect(useSession.getState().sessionToken).toBeUndefined();
    expect(useSession.getState().deviceToken).toBe('d1');
    expect(native.clearDeviceCredentials).not.toHaveBeenCalled();
  });

  it('nhận device.revoked → xoá token, về màn ghép nối', async () => {
    mount();
    const ws = online();
    act(() => {
      ws.receive(ev('device.revoked'));
      ws.serverClose(4403);
    });
    await act(async () => {});
    const s = useSession.getState();
    expect(s.deviceToken).toBeUndefined();
    expect(s.sessionToken).toBeUndefined();
    expect(s.deviceRevoked).toBe(true);
    expect(native.clearDeviceCredentials).toHaveBeenCalled();
    vi.advanceTimersByTime(60_000);
    expect(FakeWebSocket.instances).toHaveLength(1);
  });

  it('4404 ở quầy phụ → xoá token, nhớ tên, về màn ghép nối kèm lời giải thích', async () => {
    useSession.setState({ deviceName: 'Quầy 2' });
    mount('counter');
    const ws = online();
    act(() => ws.serverClose(4404));
    await act(async () => {});
    const s = useSession.getState();
    expect(s.deviceToken).toBeUndefined();
    expect(s.sessionToken).toBeUndefined();
    expect(s.deviceUnknown).toBe(true);
    expect(s.deviceRevoked).toBe(false);
    expect(s.lastDeviceName).toBe('Quầy 2');
    expect(native.clearDeviceCredentials).toHaveBeenCalled();
    vi.advanceTimersByTime(60_000);
    expect(FakeWebSocket.instances).toHaveLength(1);
  });

  it('4404 ở máy chính → chỉ bỏ phiên (vỏ tự cấp lại token máy chính), không xoá token', async () => {
    mount('main');
    const ws = online();
    act(() => ws.serverClose(4404));
    await act(async () => {});
    const s = useSession.getState();
    expect(s.sessionToken).toBeUndefined();
    expect(s.deviceToken).toBe('d1');
    expect(native.clearDeviceCredentials).not.toHaveBeenCalled();
  });

  it('4409 → màn không tương thích', () => {
    mount();
    const ws = FakeWebSocket.last();
    act(() => {
      ws.open();
      ws.receive({
        kind: 'error',
        code: 'API_VERSION_MISMATCH',
        message: 'x',
        details: { server: '2', server_app_version: '0.2.0' },
      });
      ws.serverClose(4409);
    });
    expect(screen.queryByText('nội dung')).toBeNull();
    expect(screen.getByText(/API 2/)).toBeTruthy();
  });

  it('quầy phụ Tauri: sau 3 lần nối hỏng liên tiếp gọi rediscoverServer một lần', async () => {
    native.canDiscover.mockReturnValue(true);
    mount('counter');
    online();
    act(() => FakeWebSocket.last().serverClose(1006));
    for (let i = 0; i < 5; i++) {
      act(() => vi.advanceTimersByTime(10_000));
      act(() => FakeWebSocket.last().serverClose(1006));
    }
    await act(async () => {});
    expect(native.rediscoverServer).toHaveBeenCalledOnce();
  });

  it('settings.changed id standby trên quầy desktop gọi standbyRefresh; máy chính / điện thoại thì không; đóng 4410 gọi rediscoverServer', async () => {
    native.canStandby.mockReturnValue(true);
    const a = mount('counter');
    let ws = online();
    act(() => ws.receive({ ...ev('settings.changed', ['printer.q1']) }));
    expect(native.standbyRefresh).not.toHaveBeenCalled();
    act(() => ws.receive({ ...ev('settings.changed', ['standby']) }));
    expect(native.standbyRefresh).toHaveBeenCalledOnce();

    // Máy chính đã bị thay: không tự nối lại, tìm máy chính mới.
    act(() => ws.serverClose(4410));
    await act(async () => {});
    expect(native.rediscoverServer).toHaveBeenCalledOnce();
    expect(useConnection.getState()).toMatchObject({ status: 'offline' });
    const count = FakeWebSocket.instances.length;
    act(() => vi.advanceTimersByTime(30_000));
    expect(FakeWebSocket.instances).toHaveLength(count);
    a.unmount();

    for (const mode of ['main', 'mobile'] as const) {
      native.standbyRefresh.mockClear();
      const v = mount(mode);
      ws = online();
      act(() => ws.receive({ ...ev('settings.changed', ['standby']) }));
      expect(native.standbyRefresh).not.toHaveBeenCalled();
      v.unmount();
    }
  });

  it('máy chính không tìm lại máy chính; chưa có phiên thì không nối', () => {
    native.canDiscover.mockReturnValue(true);
    mount('main');
    online();
    for (let i = 0; i < 4; i++) {
      act(() => FakeWebSocket.last().serverClose(1006));
      act(() => vi.advanceTimersByTime(10_000));
    }
    expect(native.rediscoverServer).not.toHaveBeenCalled();

    FakeWebSocket.reset();
    useSession.setState({ sessionToken: undefined });
    render(
      <ApiProvider baseUrl="http://x">
        <EventsBridge WebSocketImpl={FakeWebSocket.impl} />
      </ApiProvider>,
    );
    expect(FakeWebSocket.instances).toHaveLength(0);
  });

  it('invoice.changed → overview làm mới, report chỉ stale (không gọi API) (RF8)', async () => {
    const calls = { overview: 0, report: 0 };
    function Watch() {
      useQuery({
        queryKey: ['overview'],
        queryFn: () => ++calls.overview,
        staleTime: Infinity,
      });
      useQuery({
        queryKey: ['report', 'sales', { from: '2026-11-01' }],
        queryFn: () => ++calls.report,
        staleTime: Infinity,
      });
      return null;
    }
    render(
      <ApiProvider baseUrl="http://x:47615" mode="main">
        <Probe />
        <EventsBridge WebSocketImpl={FakeWebSocket.impl} />
        <Watch />
      </ApiProvider>,
    );
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(calls).toEqual({ overview: 1, report: 1 });
    const ws = online();
    act(() => ws.receive(ev('invoice.changed', ['i1'])));
    await act(() => vi.advanceTimersByTimeAsync(FLUSH_MS));
    expect(calls).toEqual({ overview: 2, report: 1 });
    expect(qc.getQueryState(['report', 'sales', { from: '2026-11-01' }])?.isInvalidated).toBe(true);
    expect(qc.getQueryState(['overview'])?.isInvalidated).toBe(false);
  });
});
