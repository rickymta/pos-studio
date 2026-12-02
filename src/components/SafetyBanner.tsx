import { useQuery } from '@tanstack/react-query';
import { TriangleAlert } from 'lucide-react';
import { Link } from 'react-router';
import { BACKUPS_KEY, backupWarnings } from '@/features/backup/backupModel';
import type { BackupOverview } from '@/features/backup/backupModel';
import { REPLICA_STATUS_KEY, standbyWarnings } from '@/features/standby/standbyModel';
import type { ReplicaStatusDto } from '@/features/standby/standbyModel';
import { useApi } from '@/lib/api/hooks';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

/** Banner hỏi lại mỗi chừng này (V10). */
export const SAFETY_POLL_MS = 60_000;

/**
 * Cảnh báo an toàn dữ liệu cho người có `system.backup` (hỏi `GET /backups` và
 * `GET /replica/status` mỗi 60 s): sao lưu quá hạn / lỗi / thư mục không dùng được, máy dự phòng
 * chậm (> 60 s) / mất kết nối (> 10 phút), máy chính khác cùng cửa hàng (`conflict`). Không có cảnh
 * báo thì ẩn.
 */
export function SafetyBanner() {
  const api = useApi();
  const allowed = useSession((s) => s.can('system.backup'));
  const backups = useQuery({
    queryKey: BACKUPS_KEY,
    queryFn: () => api.get<BackupOverview>('/api/v1/backups'),
    enabled: allowed,
    refetchInterval: SAFETY_POLL_MS,
  });
  const replica = useQuery({
    queryKey: REPLICA_STATUS_KEY,
    queryFn: () => api.get<ReplicaStatusDto>('/api/v1/replica/status'),
    enabled: allowed,
    refetchInterval: SAFETY_POLL_MS,
  });
  if (!allowed) return null;

  const messages: string[] = [];
  if (backups.data) {
    for (const w of backupWarnings(backups.data, new Date())) {
      if (w.severity === 'warn') messages.push(w.message);
    }
  }
  messages.push(...standbyWarnings(replica.data));
  const conflict = replica.data?.conflict;
  if (conflict) {
    messages.push(
      conflict.kind === 'another_main'
        ? vi.safety.conflictAnother(conflict.url)
        : vi.safety.conflictStale(conflict.url),
    );
  }
  if (messages.length === 0) return null;

  return (
    <div
      role="alert"
      aria-label={vi.safety.title}
      className="flex shrink-0 items-start gap-2 border-b border-amber-600 bg-amber-100 px-4 py-2 text-amber-900"
    >
      <TriangleAlert size={16} className="mt-0.5 shrink-0" />
      <div className="min-w-0 flex-1 space-y-0.5">
        {messages.map((m) => (
          <div key={m}>{m}</div>
        ))}
      </div>
      <Link to="/backup" className="shrink-0 underline">
        {vi.safety.open}
      </Link>
    </div>
  );
}
