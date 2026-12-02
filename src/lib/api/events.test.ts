import { FakeWebSocket } from '@/test/FakeWebSocket';
import { backoffDelay, createEventStream, wsUrl } from './events';

const READY = { kind: 'ready', device_id: 'dev-1', seq: 10, server_app_version: '0.1.0' };

function event(kind: string, ids: string[] = []) {
  return { kind, ids, seq: 11, at: '2026-11-28T00:00:00Z', truncated: false };
}

function start() {
  const opts = {
    onEvent: vi.fn(),
    onStatus: vi.fn(),
    onClose4401: vi.fn(),
    onClose4403: vi.fn(),
    onClose4404: vi.fn(),
    onIncompatible: vi.fn(),
  };
  const stream = createEventStream({
    url: 'ws://x/api/v1/events?api_version=1',
    hello: () => ({
      type: 'hello' as const,
      device_token: 'd1',
      session_token: 's1',
      app_version: '0.1.0',
    }),
    WebSocketImpl: FakeWebSocket.impl,
    random: () => 0.5,
    ...opts,
  });
  return { opts, stream };
}

function lastStatus(onStatus: ReturnType<typeof vi.fn>) {
  return onStatus.mock.calls.at(-1) as [string, { reason?: string; attempt: number }];
}

beforeEach(() => {
  FakeWebSocket.reset();
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('wsUrl', () => {
  it('wsUrl đổi http→ws, https→wss và thêm api_version', () => {
    expect(wsUrl('http://192.168.1.10:47615')).toBe(
      'ws://192.168.1.10:47615/api/v1/events?api_version=1',
    );
    expect(wsUrl('https://may-chinh.local/')).toBe(
      'wss://may-chinh.local/api/v1/events?api_version=1',
    );
  });
});

describe('createEventStream', () => {
  it('mở kết nối gửi hello có device_token, session_token, app_version; nhận ready → online', () => {
    const { opts, stream } = start();
    expect(lastStatus(opts.onStatus)[0]).toBe('connecting');
    const ws = FakeWebSocket.last();
    expect(ws.url).toBe('ws://x/api/v1/events?api_version=1');
    ws.open();
    expect(ws.sentJson()).toEqual([
      { type: 'hello', device_token: 'd1', session_token: 's1', app_version: '0.1.0' },
    ]);
    ws.receive(READY);
    expect(lastStatus(opts.onStatus)).toEqual(['online', { attempt: 0 }]);
    // ready đầu tiên không phát resync; sự kiện miền chuyển nguyên cho onEvent.
    ws.receive({ kind: 'heartbeat', ids: [], seq: 10, at: '', truncated: false });
    ws.receive(event('stock.changed', ['p1']));
    expect(opts.onEvent).toHaveBeenCalledTimes(1);
    expect(opts.onEvent).toHaveBeenCalledWith(event('stock.changed', ['p1']));
    stream.stop();
  });

  it('25 giây không có tin nhắn → offline/lost, thử lại sau 0,5 s, 1 s, 2 s … tối đa 10 s (random cố định 0.5)', () => {
    const { opts, stream } = start();
    const first = FakeWebSocket.last();
    first.open();
    first.receive(READY);
    vi.advanceTimersByTime(24_999);
    expect(lastStatus(opts.onStatus)[0]).toBe('online');
    vi.advanceTimersByTime(1);
    expect(lastStatus(opts.onStatus)).toEqual([
      'offline',
      { reason: 'lost', attempt: 1, nextRetryAt: expect.any(Number) as number },
    ]);
    expect(first.closedWith).toBeDefined();

    const delays: number[] = [];
    for (let i = 0; i < 7; i++) {
      const before = FakeWebSocket.instances.length;
      let waited = 0;
      while (FakeWebSocket.instances.length === before) {
        vi.advanceTimersByTime(100);
        waited += 100;
        if (waited > 20_000) throw new Error('không thử lại');
      }
      delays.push(waited);
      // Lần thử mới hỏng ngay (máy chính chưa lên).
      FakeWebSocket.last().serverClose(1006);
      expect(lastStatus(opts.onStatus)[1].reason).toBe('network');
    }
    expect(delays).toEqual([500, 1000, 2000, 4000, 8000, 10_000, 10_000]);
    // Nối lại được: attempt về 0.
    vi.advanceTimersByTime(10_000);
    const again = FakeWebSocket.last();
    again.open();
    again.receive(READY);
    expect(lastStatus(opts.onStatus)).toEqual(['online', { attempt: 0 }]);
    stream.stop();
  });

  it('backoffDelay có nhiễu ±20 % và trần 10 s', () => {
    expect(backoffDelay(0, () => 0)).toBe(400);
    expect(backoffDelay(0, () => 1)).toBe(600);
    expect(backoffDelay(10, () => 0.5)).toBe(10_000);
  });

  it('retryNow thử ngay và reset hẹn giờ', () => {
    const { stream } = start();
    FakeWebSocket.last().serverClose(1006);
    expect(FakeWebSocket.instances).toHaveLength(1);
    stream.retryNow();
    expect(FakeWebSocket.instances).toHaveLength(2);
    // Hẹn giờ cũ đã huỷ: không mở thêm kết nối khi tới hạn cũ.
    vi.advanceTimersByTime(600);
    expect(FakeWebSocket.instances).toHaveLength(2);
    // Đang nối dở thì retryNow không mở thêm.
    stream.retryNow();
    expect(FakeWebSocket.instances).toHaveLength(2);
    // Hệ điều hành báo có mạng cũng thử ngay.
    FakeWebSocket.last().serverClose(1006);
    window.dispatchEvent(new Event('online'));
    expect(FakeWebSocket.instances).toHaveLength(3);
    stream.stop();
    window.dispatchEvent(new Event('online'));
    expect(FakeWebSocket.instances).toHaveLength(3);
  });

  it('events: visibilitychange → visible khi offline thì thử kết nối ngay', () => {
    const visibility = vi.spyOn(document, 'visibilityState', 'get');
    const { stream } = start();
    const ws = FakeWebSocket.last();
    ws.open();
    ws.receive(READY);
    // Đang online: trở lại màn hình không mở thêm kết nối.
    visibility.mockReturnValue('visible');
    document.dispatchEvent(new Event('visibilitychange'));
    expect(FakeWebSocket.instances).toHaveLength(1);

    ws.serverClose(1006);
    // Ứng dụng bị ẩn: không thử.
    visibility.mockReturnValue('hidden');
    document.dispatchEvent(new Event('visibilitychange'));
    expect(FakeWebSocket.instances).toHaveLength(1);
    // Trở lại màn hình khi đang mất kết nối: thử ngay, không chờ backoff.
    visibility.mockReturnValue('visible');
    document.dispatchEvent(new Event('visibilitychange'));
    expect(FakeWebSocket.instances).toHaveLength(2);

    stream.stop();
    FakeWebSocket.last().serverClose(1006);
    document.dispatchEvent(new Event('visibilitychange'));
    expect(FakeWebSocket.instances).toHaveLength(2);
    visibility.mockRestore();
  });

  it('close 4403 → onClose4403, không nối lại; 4401 → onClose4401; 4409 → onIncompatible', () => {
    const a = start();
    FakeWebSocket.last().open();
    FakeWebSocket.last().receive({ ...event('device.revoked') });
    FakeWebSocket.last().serverClose(4403);
    expect(a.opts.onClose4403).toHaveBeenCalledOnce();
    vi.advanceTimersByTime(60_000);
    expect(FakeWebSocket.instances).toHaveLength(1);
    a.stream.retryNow();
    expect(FakeWebSocket.instances).toHaveLength(1);

    FakeWebSocket.reset();
    const b = start();
    FakeWebSocket.last().open();
    FakeWebSocket.last().serverClose(4401);
    expect(b.opts.onClose4401).toHaveBeenCalledOnce();
    vi.advanceTimersByTime(60_000);
    expect(FakeWebSocket.instances).toHaveLength(1);

    FakeWebSocket.reset();
    const c = start();
    FakeWebSocket.last().open();
    FakeWebSocket.last().receive({
      kind: 'error',
      code: 'API_VERSION_MISMATCH',
      message: 'Sai phiên bản',
      details: { server: '2', server_app_version: '0.2.0' },
    });
    FakeWebSocket.last().serverClose(4409);
    expect(c.opts.onIncompatible).toHaveBeenCalledWith({ server: '2', serverApp: '0.2.0' });
    vi.advanceTimersByTime(60_000);
    expect(FakeWebSocket.instances).toHaveLength(1);
  });

  it('close 4404 (máy chính không nhận ra token) → onClose4404, không nối lại', () => {
    const { opts, stream } = start();
    FakeWebSocket.last().open();
    FakeWebSocket.last().serverClose(4404);
    expect(opts.onClose4404).toHaveBeenCalledOnce();
    expect(opts.onClose4401).not.toHaveBeenCalled();
    vi.advanceTimersByTime(60_000);
    expect(FakeWebSocket.instances).toHaveLength(1);
    stream.stop();
  });

  it('lần ready đầu tiên sau vài lần nối hỏng cũng phát resync', () => {
    const { opts, stream } = start();
    FakeWebSocket.last().serverClose(1006);
    vi.advanceTimersByTime(600);
    const ws = FakeWebSocket.last();
    expect(FakeWebSocket.instances).toHaveLength(2);
    ws.open();
    ws.receive(READY);
    expect(lastStatus(opts.onStatus)).toEqual(['online', { attempt: 0 }]);
    expect(opts.onEvent).toHaveBeenCalledWith(expect.objectContaining({ kind: 'resync' }));
    stream.stop();
  });

  it('server.shutdown → offline/shutdown rồi nối lại; lần ready thứ hai phát resync', () => {
    const { opts, stream } = start();
    const first = FakeWebSocket.last();
    first.open();
    first.receive(READY);
    first.receive(event('server.shutdown'));
    first.serverClose(1001);
    expect(lastStatus(opts.onStatus)[0]).toBe('offline');
    expect(lastStatus(opts.onStatus)[1].reason).toBe('shutdown');
    vi.advanceTimersByTime(500);
    const second = FakeWebSocket.last();
    expect(second).not.toBe(first);
    second.open();
    second.receive(READY);
    expect(lastStatus(opts.onStatus)[0]).toBe('online');
    expect(opts.onEvent).toHaveBeenCalledWith(expect.objectContaining({ kind: 'resync' }));
    stream.stop();
    expect(second.closedWith).toBe(1000);
  });

  it('đóng 1012 (server.restarted) → nối lại ngay, lần đóng 1012 kế tiếp theo backoff; ready phát resync', () => {
    const { opts } = start();
    FakeWebSocket.last().open();
    FakeWebSocket.last().receive(READY);
    expect(lastStatus(opts.onStatus)[0]).toBe('online');
    FakeWebSocket.last().receive(event('server.restarted'));
    FakeWebSocket.last().serverClose(1012);
    // Nối lại ngay, không chờ hẹn giờ.
    expect(FakeWebSocket.instances).toHaveLength(2);
    expect(lastStatus(opts.onStatus)).toEqual(['offline', { reason: 'maintenance', attempt: 0 }]);
    // Máy chính còn đang khôi phục: bắt tay bị đóng 1012 lần nữa → chờ backoff.
    FakeWebSocket.last().open();
    FakeWebSocket.last().serverClose(1012);
    expect(FakeWebSocket.instances).toHaveLength(2);
    expect(lastStatus(opts.onStatus)[1].reason).toBe('maintenance');
    vi.advanceTimersByTime(500);
    expect(FakeWebSocket.instances).toHaveLength(3);
    opts.onEvent.mockClear();
    FakeWebSocket.last().open();
    FakeWebSocket.last().receive(READY);
    expect(lastStatus(opts.onStatus)[0]).toBe('online');
    expect(opts.onEvent.mock.calls.map((c) => (c[0] as { kind: string }).kind)).toEqual(['resync']);
  });

  it('tin hỏng bị bỏ qua, không làm vỡ kết nối', () => {
    const { opts, stream } = start();
    const ws = FakeWebSocket.last();
    ws.open();
    ws.onmessage?.({ data: '{rác' });
    ws.receive(READY);
    expect(lastStatus(opts.onStatus)[0]).toBe('online');
    stream.stop();
  });
});
