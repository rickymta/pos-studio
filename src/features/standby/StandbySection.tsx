import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { btnPrimary, btnSecondary } from '@/components/styles';
import { useWriteLock } from '@/hooks/useWriteLock';
import { reasonMessage } from '@/lib/api/errors';
import { useApi, useApiControl } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { standbyRefresh } from '@/lib/native';
import type { StandbyInfo } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { PromoteWizard } from './PromoteWizard';
import {
  formatInstant,
  REPLICA_STATUS_KEY,
  STANDBY_LOCAL_KEY,
  standbyStateLabel,
  useStandbyLocal,
} from './standbyModel';
import type { ReplicaStatusDto } from './standbyModel';

type Me = components['schemas']['MeResponse'];

const t = vi.standby;

/** Nút "Nâng làm máy chính" + hộp nâng; ẩn khi máy chưa có bản sao. */
export function PromoteButton({
  info,
  className = btnSecondary,
}: {
  info: StandbyInfo | undefined;
  className?: string;
}) {
  const control = useApiControl();
  const [open, setOpen] = useState(false);
  if (!info?.replica) return null;
  return (
    <>
      <button
        type="button"
        className={`${className} border-red-300 text-red-700`}
        onClick={() => setOpen(true)}
      >
        {t.promote}
      </button>
      {open && (
        <PromoteWizard
          info={info}
          onClose={() => setOpen(false)}
          onPromoted={() => {
            setOpen(false);
            control.refreshConnection();
          }}
        />
      )}
    </>
  );
}

/**
 * Mục "Máy dự phòng" trên quầy phụ của ứng dụng desktop (V9, V11): "Dùng máy này làm máy dự
 * phòng" (`PUT /replica/standby` với id thiết bị này, rồi vỏ nối lại ngay), trạng thái bản sao của
 * vỏ (hỏi mỗi 3 s), "Nâng làm máy chính" khi máy có bản sao. Chỉ định / bỏ chỉ định cần
 * `system.backup`.
 */
export function StandbySection() {
  const api = useApi();
  const qc = useQueryClient();
  const locked = useWriteLock();
  const sessionToken = useSession((s) => s.sessionToken);
  const canBackup = useSession((s) => s.can('system.backup'));
  const me = useQuery({
    queryKey: ['me', sessionToken],
    queryFn: () => api.get<Me>('/api/v1/auth/me'),
  });
  const remote = useQuery({
    queryKey: REPLICA_STATUS_KEY,
    queryFn: () => api.get<ReplicaStatusDto>('/api/v1/replica/status'),
    enabled: canBackup,
  });
  const local = useStandbyLocal();
  const [busy, setBusy] = useState(false);

  const selfId = me.data?.device.id;
  const info = local.data;
  const designated = remote.data
    ? remote.data.standby?.device_id === selfId
    : !!info && !['idle', 'not_standby'].includes(info.state.kind);

  async function change(designate: boolean) {
    if (!selfId) return;
    setBusy(true);
    try {
      if (designate) await api.put('/api/v1/replica/standby', { device_id: selfId });
      else await api.del('/api/v1/replica/standby');
      await standbyRefresh().catch(() => {});
      toast.success(designate ? t.designatedSelf : t.undesignated);
    } catch (e) {
      toast.error(reasonMessage(e));
    } finally {
      setBusy(false);
      void qc.invalidateQueries({ queryKey: REPLICA_STATUS_KEY });
      void qc.invalidateQueries({ queryKey: STANDBY_LOCAL_KEY });
      void qc.invalidateQueries({ queryKey: ['devices'] });
    }
  }

  return (
    <section aria-label={t.title} className="max-w-lg space-y-3 rounded-lg bg-white p-5 shadow-sm">
      <h2 className="font-semibold">{t.title}</h2>
      <p className="text-slate-500">{t.hint}</p>
      {designated && <p className="text-green-700">{t.isStandby}</p>}
      {info && (
        <dl className="grid grid-cols-[10rem_1fr] gap-y-1">
          <dt className="text-slate-500">{t.state}</dt>
          <dd>{standbyStateLabel(info)}</dd>
          <dt className="text-slate-500">{t.dataUntil}</dt>
          <dd>{info.replica ? formatInstant(info.replica.applied_at) : t.noReplica}</dd>
          {info.error && (
            <>
              <dt className="text-slate-500">{t.lastError}</dt>
              <dd className="break-words text-red-600">{info.error}</dd>
            </>
          )}
        </dl>
      )}
      <div className="flex flex-wrap gap-2">
        {canBackup && !designated && (
          <button
            type="button"
            className={btnPrimary}
            disabled={busy || locked || !selfId}
            onClick={() => void change(true)}
          >
            {t.designateSelf}
          </button>
        )}
        {canBackup && designated && (
          <button
            type="button"
            className={btnSecondary}
            disabled={busy || locked || !selfId}
            onClick={() => void change(false)}
          >
            {t.undesignate}
          </button>
        )}
        <PromoteButton info={info} />
      </div>
    </section>
  );
}
