import { useQuery } from '@tanstack/react-query';
import { TriangleAlert } from 'lucide-react';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { formatInstant, formatLag, mainStandbyLabel, REPLICA_STATUS_KEY } from './standbyModel';
import type { ReplicaStatusDto, StandbyStatusDto } from './standbyModel';

const t = vi.standby;

/** Thẻ hỏi lại mỗi chừng này khi đang mở (banner hỏi 60 s, V10). */
export const STANDBY_CARD_POLL_MS = 10_000;

const STATE_CLS: Record<StandbyStatusDto['state'], string> = {
  streaming: 'text-green-700',
  snapshotting: 'text-blue-700',
  lagging: 'text-amber-700',
  disconnected: 'text-red-600',
  never: 'text-slate-500',
};

/**
 * Trạng thái máy dự phòng nhìn từ máy chính (`GET /replica/status`, cần `system.backup`): máy nào,
 * đang sao chép / chậm / mất kết nối, độ trễ, lần xác nhận cuối; xung đột máy chính (`conflict`).
 */
export function StandbyStatusCard() {
  const api = useApi();
  const allowed = useSession((s) => s.can('system.backup'));
  const q = useQuery({
    queryKey: REPLICA_STATUS_KEY,
    queryFn: () => api.get<ReplicaStatusDto>('/api/v1/replica/status'),
    enabled: allowed,
    refetchInterval: STANDBY_CARD_POLL_MS,
  });
  if (!allowed) return null;
  const s = q.data?.standby;
  const conflict = q.data?.conflict;

  return (
    <section aria-label={t.cardTitle} className="space-y-3 rounded-lg bg-white p-5 shadow-sm">
      <h2 className="text-base font-semibold">{t.cardTitle}</h2>
      {q.isError && <p className="text-red-600">{errorMessage(q.error)}</p>}
      {q.data && !s && <p className="text-slate-500">{t.none}</p>}
      {s && (
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
          <dt className="text-slate-500">{t.device}</dt>
          <dd className="font-medium">{s.name}</dd>
          <dt className="text-slate-500">{t.state}</dt>
          <dd className={STATE_CLS[s.state]}>{mainStandbyLabel(s)}</dd>
          <dt className="text-slate-500">{t.lag}</dt>
          <dd>{s.state === 'never' ? '—' : formatLag(s.lag_rows, s.lag_seconds)}</dd>
          <dt className="text-slate-500">{t.lastAck}</dt>
          <dd>{s.last_ack_at ? formatInstant(s.last_ack_at) : '—'}</dd>
          <dt className="text-slate-500">{t.snapshotAt}</dt>
          <dd>{s.snapshot_at ? formatInstant(s.snapshot_at) : '—'}</dd>
        </dl>
      )}
      {conflict && (
        <p role="alert" className="flex items-start gap-2 rounded bg-red-50 p-2 text-red-700">
          <TriangleAlert size={16} className="mt-0.5 shrink-0" />
          {conflict.kind === 'another_main'
            ? vi.safety.conflictAnother(conflict.url)
            : vi.safety.conflictStale(conflict.url)}
        </p>
      )}
    </section>
  );
}
