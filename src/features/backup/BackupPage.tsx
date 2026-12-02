import { useQuery, useQueryClient } from '@tanstack/react-query';
import { TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { btnPrimary, btnSecondary } from '@/components/styles';
import { StandbyStatusCard } from '@/features/standby/StandbyStatusCard';
import { useWriteLock } from '@/hooks/useWriteLock';
import { errorMessage } from '@/lib/api/errors';
import { useApi, useApiControl } from '@/lib/api/hooks';
import { formatDateTime } from '@/lib/format';
import { canPickFiles } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { BackupList } from './BackupList';
import { BackupSettingsForm } from './BackupSettingsForm';
import {
  BACKUPS_KEY,
  backupKindLabel,
  backupWarnings,
  formatBytes,
  nextDailyRun,
} from './backupModel';
import type { Backup, BackupOverview } from './backupModel';
import { IntegrityPanel } from './IntegrityPanel';
import { RestoreDialog } from './RestoreDialog';
import type { RestoreSource } from './RestoreDialog';
import { UpdateSection } from './UpdateSection';

const t = vi.backup;

function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="space-y-3 rounded-lg bg-white p-5 shadow-sm">
      <h2 className="text-base font-semibold">{title}</h2>
      {children}
    </section>
  );
}

function BackupNow({ running }: { running: boolean }) {
  const api = useApi();
  const qc = useQueryClient();
  const locked = useWriteLock();
  const [withImages, setWithImages] = useState(false);
  const [busy, setBusy] = useState(false);

  async function run() {
    setBusy(true);
    try {
      const b = await api.post<Backup>('/api/v1/backups', { include_images: withImages });
      toast.success(t.created(b.file_name));
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
      void qc.invalidateQueries({ queryKey: BACKUPS_KEY });
    }
  }

  return (
    <div className="flex flex-wrap items-center gap-3">
      <button
        type="button"
        className={btnPrimary}
        disabled={busy || locked}
        onClick={() => void run()}
      >
        {busy || running ? t.running : t.backupNow}
      </button>
      <label className="flex items-center gap-2">
        <input
          type="checkbox"
          checked={withImages}
          onChange={(e) => setWithImages(e.target.checked)}
        />
        {t.includeImages}
      </label>
    </div>
  );
}

function Status({ o }: { o: BackupOverview }) {
  const now = new Date();
  const next = o.settings.enabled
    ? nextDailyRun(now, o.settings.daily_at, o.status.last_daily_date ?? null)
    : null;
  const warnings = backupWarnings(o, now);
  return (
    <div className="space-y-2">
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
        <dt className="text-slate-500">{t.lastOk}</dt>
        <dd>
          {o.status.last_ok
            ? `${formatDateTime(o.status.last_ok.finished_at)} · ${backupKindLabel(
                o.status.last_ok.kind,
              )} · ${formatBytes(o.status.last_ok.size_bytes)}`
            : t.none}
        </dd>
        {o.status.last_error && (
          <>
            <dt className="text-slate-500">{t.lastError}</dt>
            <dd className="text-red-600">
              {formatDateTime(o.status.last_error.at)} · {o.status.last_error.message}
            </dd>
          </>
        )}
        <dt className="text-slate-500">{t.nextRun}</dt>
        <dd>{next ? formatDateTime(next.toISOString()) : t.autoOff}</dd>
        <dt className="text-slate-500">{t.dirEffective}</dt>
        <dd className="break-all">{o.status.dir_effective}</dd>
      </dl>
      {warnings.map((w) => (
        <p
          key={w.kind}
          role={w.severity === 'warn' ? 'alert' : undefined}
          className={`flex items-start gap-2 rounded p-2 ${
            w.severity === 'warn' ? 'bg-red-50 text-red-700' : 'bg-amber-50 text-amber-800'
          }`}
        >
          <TriangleAlert size={16} className="mt-0.5 shrink-0" />
          {w.message}
        </p>
      ))}
    </div>
  );
}

/**
 * Trang "Sao lưu & an toàn" (`system.backup`): sao lưu (trạng thái, sao lưu ngay, danh sách), cài
 * đặt, khôi phục (chỉ trên máy chính), máy dự phòng, kiểm tra toàn vẹn, cập nhật (desktop).
 */
export function BackupPage() {
  const api = useApi();
  const isMain = useApiControl().mode === 'main';
  const [restore, setRestore] = useState<RestoreSource | null>(null);
  const q = useQuery({
    queryKey: BACKUPS_KEY,
    queryFn: () => api.get<BackupOverview>('/api/v1/backups'),
  });
  const o = q.data;

  return (
    <div className="max-w-4xl space-y-4 p-4">
      <h1 className="text-lg font-semibold">{t.title}</h1>
      {q.isError && <p className="text-red-600">{errorMessage(q.error)}</p>}
      {o && (
        <>
          <Card title={t.backupTitle}>
            <Status o={o} />
            <BackupNow running={o.status.running} />
          </Card>
          <Card title={t.settingsTitle}>
            <BackupSettingsForm
              // Dựng lại form khi cài đặt trên máy chính đổi (lưu xong / thiết bị khác sửa).
              key={JSON.stringify(o.settings)}
              settings={o.settings}
              dirEffective={o.status.dir_effective}
              isMain={isMain}
            />
          </Card>
          <Card title={t.listTitle}>
            <BackupList
              items={o.items}
              onRestore={isMain ? (backup) => setRestore({ kind: 'list', backup }) : undefined}
            />
          </Card>
          <Card title={t.restoreTitle}>
            <p className="text-slate-500">{t.restoreHint}</p>
            {isMain ? (
              <button
                type="button"
                className={btnSecondary}
                onClick={() => setRestore({ kind: 'file' })}
              >
                {t.restoreFromFile}
              </button>
            ) : (
              <p className="text-slate-500">{t.restoreMainOnly}</p>
            )}
          </Card>
        </>
      )}
      <StandbyStatusCard />
      <Card title={t.integrityTitle}>
        <IntegrityPanel />
      </Card>
      {canPickFiles() && (
        <Card title={vi.update.title}>
          <UpdateSection />
        </Card>
      )}
      {restore && <RestoreDialog source={restore} onClose={() => setRestore(null)} />}
    </div>
  );
}
