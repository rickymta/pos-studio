import { apiVersion, createApiClient } from '@/lib/api/client';
import type { VersionMismatch } from '@/lib/api/client';
import type { components } from '@/lib/api/schema';
import { compareApi } from './connectModel';
import { isStaleHealth } from './epochFence';

export type Health = components['schemas']['HealthResponse'];

export type ServerCheck =
  | { kind: 'ok'; health: Health }
  | { kind: 'unreachable' }
  | { kind: 'not-setup' }
  | { kind: 'incompatible'; server: string; serverApp?: string }
  /** Máy chính cũ: đã bị thay, hoặc kỷ nguyên thấp hơn kỷ nguyên đã thấy (V12). */
  | { kind: 'stale'; health: Health };

const TIMED_OUT = Symbol('timeout');

/**
 * Gọi `GET /health` của địa chỉ (không token) và xét có dùng được làm máy chính không. Có
 * `timeoutMs` thì quá hạn coi như không tới được (điện thoại thử lần lượt nhiều địa chỉ trong QR).
 * Máy trả lời là máy chính cũ (rào kỷ nguyên) → `stale`.
 */
export async function checkServer(
  url: string,
  opts: { timeoutMs?: number } = {},
): Promise<ServerCheck> {
  let mismatch: VersionMismatch | null = null;
  const client = createApiClient({
    baseUrl: url,
    getTokens: () => ({}),
    onUnauthenticated: () => {},
    onVersionMismatch: (m) => {
      mismatch = m;
    },
  });
  let health: Health;
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const req = client.get<Health>('/api/v1/health');
    if (opts.timeoutMs === undefined) {
      health = await req;
    } else {
      req.catch(() => {});
      const timeout = new Promise<typeof TIMED_OUT>((resolve) => {
        timer = setTimeout(() => resolve(TIMED_OUT), opts.timeoutMs);
      });
      const r = await Promise.race([req, timeout]);
      if (r === TIMED_OUT) return { kind: 'unreachable' };
      health = r;
    }
  } catch {
    const m = mismatch as VersionMismatch | null;
    return m
      ? { kind: 'incompatible', server: m.server, serverApp: m.serverApp }
      : { kind: 'unreachable' };
  } finally {
    clearTimeout(timer);
  }
  if (compareApi(apiVersion(), health.api_version) !== 'ok') {
    return { kind: 'incompatible', server: health.api_version, serverApp: health.app_version };
  }
  if (health.setup_required) return { kind: 'not-setup' };
  if (isStaleHealth(health)) return { kind: 'stale', health };
  return { kind: 'ok', health };
}
