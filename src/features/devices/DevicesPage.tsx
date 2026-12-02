import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Plus } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { REPLICA_STATUS_KEY } from '@/features/standby/standbyModel';
import { StandbyStatusCard } from '@/features/standby/StandbyStatusCard';
import { useWriteLock } from '@/hooks/useWriteLock';
import { errorMessage, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { formatDateTime } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { AddDeviceDialog } from './AddDeviceDialog';
import { canBeStandby, canRepair, canRevoke, deviceStatus } from './devicesModel';
import type { Device } from './devicesModel';

type Health = components['schemas']['HealthResponse'];
type RenameDeviceRequest = components['schemas']['RenameDeviceRequest'];

const t = vi.devices;

/** Khi hộp "Thêm thiết bị" mở: hỏi lại danh sách định kỳ, phòng khi kênh sự kiện đang rớt. */
const POLL_WHILE_PAIRING_MS = 3000;

function RenameDialog({ device, onClose }: { device: Device; onClose: () => void }) {
  const api = useApi();
  const qc = useQueryClient();
  const [name, setName] = useState(device.name);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  async function save() {
    if (!name.trim()) {
      setError(t.nameRequired);
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const body: RenameDeviceRequest = { name: name.trim() };
      await api.patch<Device>(`/api/v1/devices/${device.id}`, body);
      await qc.invalidateQueries({ queryKey: ['devices'] });
      toast.success(t.renamedToast);
      onClose();
    } catch (e) {
      setError(reasonMessage(e));
      setSaving(false);
    }
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={t.renameTitle}
      widthClass="w-[26rem]"
      onKeyDown={(e) => {
        if (e.key === 'Enter' && !(e.target instanceof HTMLButtonElement)) {
          e.preventDefault();
          void save();
        }
      }}
      footer={
        <>
          <button type="button" className={btnSecondary} onClick={onClose}>
            {vi.common.cancel}
          </button>
          <button
            type="button"
            className={btnPrimary}
            disabled={saving}
            onClick={() => void save()}
          >
            {vi.common.save}
          </button>
        </>
      }
    >
      <Field label={t.name} error={error ?? undefined}>
        <input
          className={inputCls}
          value={name}
          maxLength={50}
          autoFocus
          onChange={(e) => setName(e.target.value)}
        />
      </Field>
    </Modal>
  );
}

function DevicesContent() {
  const api = useApi();
  const qc = useQueryClient();
  const [adding, setAdding] = useState<{ replace?: { id: string; name: string } } | null>(null);
  const [renaming, setRenaming] = useState<Device | null>(null);
  const [revoking, setRevoking] = useState<Device | null>(null);
  /** "Ghép lại" một thiết bị chưa thu hồi: hỏi trước, vì máy đang dùng sẽ bị ngắt (N2). */
  const [repairing, setRepairing] = useState<Device | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const canBackup = useSession((s) => s.can('system.backup'));
  const locked = useWriteLock();
  const devices = useQuery({
    queryKey: ['devices'],
    queryFn: () => api.get<Device[]>('/api/v1/devices'),
    refetchInterval: adding ? POLL_WHILE_PAIRING_MS : false,
  });
  const health = useQuery({
    queryKey: ['health'],
    queryFn: () => api.get<Health>('/api/v1/health'),
  });
  const mainApp = health.data?.app_version;

  // "Lần cuối … phút trước" tự cập nhật.
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(timer);
  }, []);

  const onPaired = useCallback((d: Device) => {
    setAdding(null);
    toast.success(t.pairedToast(d.name));
  }, []);

  async function revoke(d: Device) {
    setRevoking(null);
    try {
      await api.post<Device>(`/api/v1/devices/${d.id}/revoke`);
      toast.success(t.revokedToast);
    } catch (e) {
      toast.error(reasonMessage(e));
    } finally {
      void qc.invalidateQueries({ queryKey: ['devices'] });
    }
  }

  /** Chỉ định / bỏ chỉ định máy dự phòng (V9, `system.backup`); mọi client nhận `settings.changed`. */
  async function setStandby(d: Device, on: boolean) {
    try {
      if (on) await api.put('/api/v1/replica/standby', { device_id: d.id });
      else await api.del('/api/v1/replica/standby');
      toast.success(on ? t.standbySet(d.name) : t.standbyCleared);
    } catch (e) {
      toast.error(reasonMessage(e));
    } finally {
      void qc.invalidateQueries({ queryKey: ['devices'] });
      void qc.invalidateQueries({ queryKey: REPLICA_STATUS_KEY });
    }
  }

  return (
    <div className="space-y-4 p-4">
      <div className="flex items-center justify-between">
        <h1 className="text-lg font-semibold">{t.title}</h1>
        <button
          type="button"
          className={`${btnPrimary} flex items-center gap-1`}
          onClick={() => setAdding({})}
        >
          <Plus size={16} />
          {t.add}
        </button>
      </div>

      {devices.isPending && <p className="text-slate-500">{vi.catalog.common.loading}</p>}
      {devices.isError && <p className="text-red-600">{errorMessage(devices.error)}</p>}
      {devices.data && devices.data.length === 0 && <p className="text-slate-500">{t.empty}</p>}
      {devices.data && devices.data.length > 0 && (
        <table className="w-full rounded-lg bg-white text-left shadow-sm">
          <thead className="border-b border-slate-200 text-slate-500">
            <tr>
              <th className="px-3 py-2 font-medium">{t.name}</th>
              <th className="px-3 py-2 font-medium">{t.kind}</th>
              <th className="px-3 py-2 font-medium">{t.status}</th>
              <th className="px-3 py-2 font-medium">{t.lastIp}</th>
              <th className="px-3 py-2 font-medium">{t.appVersion}</th>
              <th className="px-3 py-2 font-medium">{t.pairedAt}</th>
              <th className="px-3 py-2 font-medium">{t.actions}</th>
            </tr>
          </thead>
          <tbody>
            {devices.data.map((d) => {
              const st = deviceStatus(d, now);
              const differs = !!d.app_version && !!mainApp && d.app_version !== mainApp;
              return (
                <tr key={d.id} className="border-b border-slate-100 last:border-0">
                  <td className="px-3 py-2">
                    <span className="font-medium">{d.name}</span>
                    {d.is_current && (
                      <span className="ml-2 rounded bg-blue-100 px-1.5 py-0.5 text-xs text-blue-700">
                        {t.current}
                      </span>
                    )}
                  </td>
                  <td className="px-3 py-2">
                    {t.kinds[d.kind]}
                    {d.is_standby && (
                      <span className="ml-2 rounded bg-emerald-100 px-1.5 py-0.5 text-xs text-emerald-800">
                        {t.standbyBadge}
                      </span>
                    )}
                  </td>
                  <td
                    className={`px-3 py-2 ${
                      st.kind === 'online'
                        ? 'text-green-700'
                        : st.kind === 'revoked'
                          ? 'text-red-600'
                          : 'text-slate-500'
                    }`}
                  >
                    {st.label}
                  </td>
                  <td className="px-3 py-2 font-mono">{d.last_ip ?? ''}</td>
                  <td
                    className={`px-3 py-2 ${differs ? 'font-medium text-red-600' : ''}`}
                    title={differs ? t.versionDiffers(mainApp) : undefined}
                  >
                    {d.app_version ?? ''}
                  </td>
                  <td className="px-3 py-2">{formatDateTime(d.paired_at)}</td>
                  <td className="space-x-2 px-3 py-2 whitespace-nowrap">
                    <button
                      type="button"
                      className="text-blue-700 hover:underline"
                      onClick={() => setRenaming(d)}
                    >
                      {t.rename}
                    </button>
                    {canRepair(d) && (
                      <button
                        type="button"
                        className="text-blue-700 hover:underline"
                        onClick={() =>
                          d.revoked_at
                            ? setAdding({ replace: { id: d.id, name: d.name } })
                            : setRepairing(d)
                        }
                      >
                        {t.repair}
                      </button>
                    )}
                    {canBackup && canBeStandby(d) && (
                      <button
                        type="button"
                        className="text-blue-700 hover:underline disabled:opacity-50"
                        disabled={locked}
                        title={d.is_standby ? undefined : t.standbyOnlyDesktop}
                        onClick={() => void setStandby(d, !d.is_standby)}
                      >
                        {d.is_standby ? t.unmakeStandby : t.makeStandby}
                      </button>
                    )}
                    {canRevoke(d) && (
                      <button
                        type="button"
                        className="text-red-600 hover:underline"
                        onClick={() => setRevoking(d)}
                      >
                        {t.revoke}
                      </button>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}

      {canBackup && <StandbyStatusCard />}

      {adding && (
        <AddDeviceDialog
          replace={adding.replace}
          devices={devices.data}
          onClose={() => setAdding(null)}
          onPaired={onPaired}
        />
      )}
      {renaming && <RenameDialog device={renaming} onClose={() => setRenaming(null)} />}
      <ConfirmDialog
        open={revoking !== null}
        title={revoking ? t.revokeTitle(revoking.name) : ''}
        body={t.revokeConfirm}
        confirmLabel={t.revoke}
        danger
        onConfirm={() => revoking && void revoke(revoking)}
        onCancel={() => setRevoking(null)}
      />
      <ConfirmDialog
        open={repairing !== null}
        title={repairing ? t.repairActiveTitle(repairing.name) : ''}
        body={t.repairActiveConfirm}
        confirmLabel={t.repairActiveSubmit}
        danger
        onConfirm={() => {
          if (repairing) setAdding({ replace: { id: repairing.id, name: repairing.name } });
          setRepairing(null);
        }}
        onCancel={() => setRepairing(null)}
      />
    </div>
  );
}

/** Trang Thiết bị (`/devices`, quyền `system.devices`, N17). */
export function DevicesPage() {
  return (
    <RequirePermission perm="system.devices">
      <DevicesContent />
    </RequirePermission>
  );
}
