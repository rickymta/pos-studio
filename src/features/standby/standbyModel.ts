import { useQuery } from '@tanstack/react-query';
import { formatBytes } from '@/features/backup/backupModel';
import type { components } from '@/lib/api/schema';
import { formatDate } from '@/lib/format';
import { standbyStatus } from '@/lib/native';
import type { StandbyInfo } from '@/lib/native';
import { vi } from '@/locales/vi';

export type ReplicaStatusDto = components['schemas']['ReplicaStatusDto'];
export type StandbyStatusDto = components['schemas']['StandbyStatusDto'];

/** Cùng khoá với `SafetyBanner`: `GET /replica/status`. */
export const REPLICA_STATUS_KEY = ['replica-status'] as const;
/** Trạng thái máy dự phòng của vỏ trên quầy này (`standbyStatus()`). */
export const STANDBY_LOCAL_KEY = ['standby-local'] as const;
/** Quầy dự phòng hỏi vỏ mỗi chừng này. */
export const STANDBY_POLL_MS = 3000;
/** Bản sao không cập nhật quá chừng này thì cảnh báo đỏ trước khi nâng. */
export const REPLICA_STALE_MS = 24 * 3600_000;

const t = vi.standby;

/** ISO-8601 → `HH:mm:ss dd/MM/yyyy` theo giờ máy ("dữ liệu tới …"). */
export function formatInstant(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  const p = (n: number) => String(n).padStart(2, '0');
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())} ${formatDate(iso)}`;
}

/** Số giây → "12 giây" / "3 phút" / "2 giờ 5 phút". */
export function formatDuration(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return t.seconds(s);
  const m = Math.floor(s / 60);
  if (m < 60) return t.minutes(m);
  const h = Math.floor(m / 60);
  return t.hours(h, m % 60);
}

/** Độ trễ máy dự phòng: số thay đổi chưa sao và tuổi của thay đổi cũ nhất; kịp → "Đã kịp". */
export function formatLag(rows: number, seconds: number | null | undefined): string {
  if (rows <= 0) return t.caughtUp;
  return seconds === null || seconds === undefined
    ? t.lagRows(rows)
    : t.lagRowsSecs(rows, formatDuration(seconds));
}

/** Nhãn trạng thái `Replicator` trên quầy dự phòng. */
export function standbyStateLabel(info: Pick<StandbyInfo, 'state'>): string {
  const s = info.state;
  switch (s.kind) {
    case 'idle':
      return t.states.idle;
    case 'not_standby':
      return t.states.notStandby;
    case 'connecting':
      return t.states.connecting;
    case 'snapshot':
      return t.states.snapshot(formatBytes(s.received), formatBytes(s.total));
    case 'streaming':
      return t.states.streaming;
    case 'paused':
      return (t.paused as Record<string, string>)[s.code] ?? t.pausedOther(s.code);
  }
}

/** Nhãn trạng thái máy dự phòng nhìn từ máy chính (`StandbyStatusDto.state`). */
export function mainStandbyLabel(s: Pick<StandbyStatusDto, 'state'>): string {
  return t.mainStates[s.state];
}

export interface PromoteCheck {
  /** Có bản sao để nâng không. */
  canPromote: boolean;
  /** Lý do không nâng được. */
  block?: string;
  /** Cảnh báo đỏ (vẫn cho nâng). */
  warnings: string[];
}

/**
 * Điều kiện nâng: chưa có bản sao (hoặc bản sao không có tên cửa hàng để xác nhận) → không nâng;
 * bản sao không cập nhật trong 24 giờ → cảnh báo đỏ (dữ liệu từ lúc đó sẽ mất).
 */
export function promoteBlockers(
  info: Pick<StandbyInfo, 'replica'> | undefined,
  now: number = Date.now(),
): PromoteCheck {
  const r = info?.replica;
  if (!r) return { canPromote: false, block: t.noReplicaBlock, warnings: [] };
  if (!r.store_name?.trim()) return { canPromote: false, block: t.noStoreName, warnings: [] };
  const warnings: string[] = [];
  const at = Date.parse(r.applied_at);
  if (Number.isNaN(at) || now - at > REPLICA_STALE_MS) warnings.push(t.staleReplica);
  return { canPromote: true, warnings };
}

/** Bỏ khoảng trắng thừa, không phân biệt hoa thường (như `store_name_matches` của vỏ). */
export function storeNameMatches(typed: string, name: string | null | undefined): boolean {
  const norm = (s: string) => s.trim().split(/\s+/).join(' ').toLocaleLowerCase('vi');
  return !!name?.trim() && norm(typed) === norm(name);
}

/** Lời giải thích cho mã lỗi `promoteStandby`. */
export function promoteErrorMessage(code: unknown): string {
  const c = typeof code === 'string' ? code : '';
  return (vi.promote.errors as Record<string, string>)[c] ?? vi.promote.failed(c || '?');
}

/**
 * Cảnh báo về máy dự phòng cho banner của máy chính (V10): chậm (> 60 s), mất kết nối (> 10 phút),
 * chỉ định đã lâu mà chưa nối lần nào.
 */
export function standbyWarnings(dto: ReplicaStatusDto | undefined): string[] {
  const s = dto?.standby;
  if (!s) return [];
  switch (s.state) {
    case 'lagging':
      return [vi.safety.standbyLagging(s.name, formatLag(s.lag_rows, s.lag_seconds))];
    case 'disconnected':
      return [
        vi.safety.standbyDisconnected(
          s.name,
          s.disconnected_at || s.last_ack_at
            ? formatInstant((s.disconnected_at ?? s.last_ack_at) as string)
            : null,
        ),
      ];
    default:
      return [];
  }
}

/** Trạng thái máy dự phòng của vỏ, hỏi mỗi 3 s (đang chụp / đang sao chép / dữ liệu tới lúc nào). */
export function useStandbyLocal(enabled = true) {
  return useQuery<StandbyInfo>({
    queryKey: STANDBY_LOCAL_KEY,
    queryFn: standbyStatus,
    enabled,
    refetchInterval: STANDBY_POLL_MS,
  });
}

/** Mã lỗi vỏ khi chặn hai máy chính (V12). */
export type MainConflictCode = 'MAIN_SUPERSEDED' | 'ANOTHER_MAIN_RUNNING';

export function isMainConflict(code: string | null | undefined): code is MainConflictCode {
  return code === 'MAIN_SUPERSEDED' || code === 'ANOTHER_MAIN_RUNNING';
}
