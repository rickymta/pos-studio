// Client WebSocket thuần (không React) cho `/api/v1/events`: bắt tay `hello`, nhận sự kiện, coi
// là mất khi im lặng quá lâu, tự nối lại có backoff, xử lý mã đóng của máy chính (N7–N9).
import type { ConnectionStatus, OfflineReason, StatusInfo } from '@/stores/connection';
import { apiVersion, versionMismatch } from './client';
import type { VersionMismatch } from './client';
import type { components } from './schema';

export type EventKind = components['schemas']['EventKindDto'];
export type ServerEvent = components['schemas']['EventDto'];
export type WsHello = components['schemas']['WsHelloDto'];

/** Mã đóng của máy chính (xem `routes/events.rs`). */
export const CLOSE = {
  NORMAL: 1000,
  GOING_AWAY: 1001,
  /** Máy chính khôi phục dữ liệu (`server.restarted`, M7): nối lại ngay rồi làm mới toàn bộ. */
  SERVICE_RESTART: 1012,
  BAD_HELLO: 4400,
  UNAUTHENTICATED: 4401,
  DEVICE_REVOKED: 4403,
  DEVICE_UNKNOWN: 4404,
  VERSION_MISMATCH: 4409,
  /** Máy chính này đã bị máy chính mới thay (`MAIN_SUPERSEDED`, V12): không tự nối lại. */
  MAIN_SUPERSEDED: 4410,
} as const;

/** Không nhận được tin nào (kể cả `heartbeat` mỗi 10 giây) trong từng này thì coi là mất (N8). */
export const SILENCE_MS = 25_000;
const BACKOFF_BASE_MS = 500;
const BACKOFF_MAX_MS = 10_000;
/** Mã client tự đóng khi máy chính im lặng (dải 4000–4999 dành cho ứng dụng). */
const CLOSE_SILENT = 4000;

/** `min(10 s, 0,5 s × 2^attempt) × (0,8..1,2)` (N9). */
export function backoffDelay(attempt: number, random: () => number = Math.random): number {
  const base = Math.min(BACKOFF_MAX_MS, BACKOFF_BASE_MS * 2 ** attempt);
  return Math.round(base * (0.8 + 0.4 * random()));
}

/** `http(s)://host:port` → `ws(s)://host:port/api/v1/events?api_version=…`. */
export function wsUrl(baseUrl: string): string {
  const base = baseUrl.replace(/\/+$/, '').replace(/^http(s?):\/\//i, 'ws$1://');
  return `${base}/api/v1/events?api_version=${encodeURIComponent(apiVersion())}`;
}

export interface EventStreamOptions {
  url: string;
  /** Gọi mỗi lần nối, để lấy token mới nhất. */
  hello: () => WsHello;
  /** Sự kiện miền và tin điều khiển (`server.shutdown`, `session.revoked`, `device.revoked`); kết
   * nối lại thì nhận `resync` (làm mới toàn bộ). Không nhận `ready`, `heartbeat`, `error`. */
  onEvent: (e: ServerEvent) => void;
  onStatus: (status: ConnectionStatus, info: StatusInfo) => void;
  /** Phiên sai / hết hạn / bị huỷ: không tự nối lại. */
  onClose4401: () => void;
  /** Thiết bị bị thu hồi: không tự nối lại. */
  onClose4403: () => void;
  /** Máy chính không nhận ra token thiết bị: không tự nối lại. */
  onClose4404: () => void;
  /** Khác phiên bản API: không tự nối lại. */
  onIncompatible: (d: VersionMismatch) => void;
  /** Máy chính đã bị thay (4410): không tự nối lại; nơi gọi tìm máy chính mới. */
  onClose4410?: () => void;
  WebSocketImpl?: typeof WebSocket;
  random?: () => number;
}

export interface EventStream {
  stop(): void;
  /** Thử nối lại ngay (bỏ hẹn giờ backoff); đang nối hoặc đã dừng thì không làm gì. */
  retryNow(): void;
}

type Incoming = { kind?: unknown } & Record<string, unknown>;

export function createEventStream(opts: EventStreamOptions): EventStream {
  const Impl = opts.WebSocketImpl ?? WebSocket;
  const random = opts.random ?? Math.random;
  let ws: WebSocket | null = null;
  let opened = false;
  let shutdownSeen = false;
  let mismatch: VersionMismatch | null = null;
  let everReady = false;
  let failures = 0;
  /** Số lần đóng 1012 liên tiếp chưa có `ready` (lần đầu nối lại ngay, sau đó theo backoff). */
  let restarts = 0;
  let lastSeq: number | undefined;
  let silenceTimer: ReturnType<typeof setTimeout> | undefined;
  let retryTimer: ReturnType<typeof setTimeout> | undefined;
  /** Đã dừng (stop) hoặc máy chính từ chối hẳn (4401/4403/4404/4409). */
  let done = false;
  /** Trạng thái báo ra gần nhất. */
  let status: ConnectionStatus = 'connecting';

  function report(next: ConnectionStatus, info: StatusInfo) {
    status = next;
    opts.onStatus(next, info);
  }

  function clearTimers() {
    clearTimeout(silenceTimer);
    clearTimeout(retryTimer);
    silenceTimer = undefined;
    retryTimer = undefined;
  }

  function armSilence() {
    clearTimeout(silenceTimer);
    silenceTimer = setTimeout(() => drop(opened ? 'lost' : 'network'), SILENCE_MS);
  }

  /** Bỏ socket hiện tại mà không chờ `onclose` của nó. */
  function detach(code: number) {
    const s = ws;
    ws = null;
    if (!s) return;
    s.onopen = null;
    s.onmessage = null;
    s.onclose = null;
    s.onerror = null;
    try {
      s.close(code);
    } catch {
      // Đã đóng.
    }
  }

  function scheduleRetry(reason: OfflineReason) {
    const delay = backoffDelay(failures, random);
    failures += 1;
    const nextRetryAt = Date.now() + delay;
    report('offline', { reason, attempt: failures, nextRetryAt });
    clearTimeout(retryTimer);
    retryTimer = setTimeout(() => {
      retryTimer = undefined;
      connect();
    }, delay);
  }

  function drop(reason: OfflineReason) {
    clearTimers();
    detach(CLOSE_SILENT);
    if (!done) scheduleRetry(reason);
  }

  function handleMessage(raw: unknown) {
    let msg: Incoming;
    try {
      msg = JSON.parse(String(raw)) as Incoming;
    } catch {
      return;
    }
    if (typeof msg.seq === 'number') lastSeq = msg.seq;
    switch (msg.kind) {
      case 'ready': {
        // Kết nối lại, hoặc lần đầu nối được sau vài lần hỏng (màn hình có thể đã cũ / lỗi khi
        // chờ): sự kiện trong lúc mất không được phát lại → làm mới toàn bộ (N9).
        const resync = everReady || failures > 0;
        failures = 0;
        restarts = 0;
        report('online', { attempt: 0 });
        if (resync) {
          opts.onEvent({
            kind: 'resync',
            ids: [],
            seq: lastSeq ?? 0,
            at: new Date().toISOString(),
            truncated: false,
            origin_device_id: null,
          });
        }
        everReady = true;
        return;
      }
      case 'heartbeat':
        return;
      case 'error':
        if (msg.code === 'API_VERSION_MISMATCH') mismatch = versionMismatch(msg.details);
        return;
      case 'server.shutdown':
        shutdownSeen = true;
        break;
    }
    if (typeof msg.kind === 'string') opts.onEvent(msg as unknown as ServerEvent);
  }

  function handleClose(code: number) {
    clearTimers();
    ws = null;
    if (done) return;
    switch (code) {
      case CLOSE.UNAUTHENTICATED:
        done = true;
        opts.onClose4401();
        return;
      case CLOSE.DEVICE_REVOKED:
        done = true;
        opts.onClose4403();
        return;
      case CLOSE.DEVICE_UNKNOWN:
        done = true;
        opts.onClose4404();
        return;
      case CLOSE.VERSION_MISMATCH:
        done = true;
        opts.onIncompatible(mismatch ?? { server: '?' });
        return;
      case CLOSE.MAIN_SUPERSEDED:
        done = true;
        report('offline', { reason: 'lost', attempt: failures });
        opts.onClose4410?.();
        return;
    }
    if (code === CLOSE.SERVICE_RESTART) {
      restarts += 1;
      if (restarts === 1) {
        // Máy chính vừa khôi phục xong (hoặc bắt đầu): nối lại ngay, không chờ backoff. Lần
        // `ready` sau đó phát `resync` vì dữ liệu đã thay toàn bộ.
        report('offline', { reason: 'maintenance', attempt: failures });
        connect();
        return;
      }
      scheduleRetry('maintenance');
      return;
    }
    const reason: OfflineReason =
      code === CLOSE.GOING_AWAY || shutdownSeen ? 'shutdown' : opened ? 'lost' : 'network';
    scheduleRetry(reason);
  }

  function connect() {
    if (done || ws) return;
    opened = false;
    shutdownSeen = false;
    mismatch = null;
    // Lần đầu mở: "đang kết nối" (không khoá ghi); các lần thử lại giữ nguyên "mất kết nối".
    if (!everReady && failures === 0) report('connecting', { attempt: 0 });
    let s: WebSocket;
    try {
      s = new Impl(opts.url);
    } catch {
      scheduleRetry('network');
      return;
    }
    ws = s;
    armSilence();
    s.onopen = () => {
      opened = true;
      armSilence();
      const hello: WsHello = { ...opts.hello() };
      if (lastSeq !== undefined && hello.last_seq == null) hello.last_seq = lastSeq;
      try {
        s.send(JSON.stringify(hello));
      } catch {
        drop('lost');
      }
    };
    s.onmessage = (ev: MessageEvent) => {
      armSilence();
      handleMessage(ev.data);
    };
    s.onclose = (ev: CloseEvent) => handleClose(ev.code);
    // `onerror` luôn đi kèm `onclose`; xử lý ở đó.
    s.onerror = null;
  }

  function retryNow() {
    if (done || ws) return;
    clearTimeout(retryTimer);
    retryTimer = undefined;
    connect();
  }

  const onOnline = () => retryNow();
  // Ứng dụng trở lại màn hình (điện thoại mở khoá, chuyển app): đang mất kết nối thì thử ngay,
  // không chờ hẹn giờ backoff (A8).
  const onVisible = () => {
    if (document.visibilityState === 'visible' && status !== 'online') retryNow();
  };
  if (typeof window !== 'undefined') window.addEventListener('online', onOnline);
  if (typeof document !== 'undefined') document.addEventListener('visibilitychange', onVisible);

  connect();

  return {
    stop() {
      done = true;
      clearTimers();
      detach(CLOSE.NORMAL);
      if (typeof window !== 'undefined') window.removeEventListener('online', onOnline);
      if (typeof document !== 'undefined') {
        document.removeEventListener('visibilitychange', onVisible);
      }
    },
    retryNow,
  };
}
