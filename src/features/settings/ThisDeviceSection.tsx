import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { btnSecondary } from '@/components/styles';
import { freshPosState, POS_STORAGE_KEY, usePosStore } from '@/features/pos/posStore';
import { StandbySection } from '@/features/standby/StandbySection';
import { APP_VERSION } from '@/lib/api/client';
import { useApi, useApiControl, useBaseUrl } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { canStandby, forgetServer, isClientMode } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

type Me = components['schemas']['MeResponse'];

const t = vi.thisDevice;

/** Quầy này còn hoá đơn chờ có dòng hàng (sẽ mất khi quên máy chính, N21). */
function hasPendingTabs(): boolean {
  return usePosStore.getState().tabs.some((x) => x.lines.length > 0);
}

/**
 * Mục "Thiết bị này" trong Cài đặt: tên, loại, chế độ, địa chỉ máy chính (quầy phụ), bản ứng dụng.
 * Quầy phụ + quyền `system.devices` có "Quên máy chính" (N16): xoá token, địa chỉ, hoá đơn chờ
 * (`pos.tabs.v1`, vì chứa id hàng của cửa hàng cũ, N21) và phiên, về màn chọn chế độ. Quầy phụ
 * của ứng dụng desktop + quyền `system.backup` có thêm mục "Máy dự phòng" (`StandbySection`).
 *
 * `compact`: dùng trong trang "Tài khoản và thiết bị" của điện thoại (rộng hết màn, cột nhãn hẹp,
 * địa chỉ dài tự xuống dòng).
 */
export function ThisDeviceSection({ compact = false }: { compact?: boolean } = {}) {
  const api = useApi();
  const control = useApiControl();
  const baseUrl = useBaseUrl();
  const sessionToken = useSession((s) => s.sessionToken);
  const canForget = useSession((s) => s.can('system.devices'));
  const canBackup = useSession((s) => s.can('system.backup'));
  const knownName = useSession((s) => s.deviceName);
  // Cùng khoá với Layout nên không gọi thêm.
  const me = useQuery({
    queryKey: ['me', sessionToken],
    queryFn: () => api.get<Me>('/api/v1/auth/me'),
  });
  const [confirm, setConfirm] = useState<{ tabs: boolean } | null>(null);
  const counter = isClientMode(control.mode);
  const device = me.data?.device;

  async function forget() {
    setConfirm(null);
    try {
      await forgetServer();
    } catch {
      toast.error(t.forgetFailed);
      return;
    }
    usePosStore.setState(freshPosState());
    localStorage.removeItem(POS_STORAGE_KEY);
    useSession.getState().clearDevice();
    control.refreshConnection();
  }

  const rows: [string, string][] = [
    [t.name, device?.name ?? knownName ?? ''],
    [t.kind, device ? vi.devices.kinds[device.kind] : ''],
    [t.mode, control.mode ? vi.mode[control.mode] : ''],
    ...(counter ? [[t.server, baseUrl] as [string, string]] : []),
    [t.appVersion, APP_VERSION],
  ];

  // Quầy phụ của ứng dụng desktop: máy dự phòng (V9).
  const standby = control.mode === 'counter' && canStandby() && canBackup;

  return (
    <>
      <div
        className={`space-y-3 rounded-lg bg-white shadow-sm ${compact ? 'p-4' : 'max-w-lg p-5'}`}
      >
        {compact && <h2 className="font-semibold">{t.title}</h2>}
        <dl
          className={`grid gap-y-1 ${compact ? 'grid-cols-[8.5rem_1fr] gap-x-2' : 'grid-cols-[10rem_1fr]'}`}
        >
          {rows.map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-slate-500">{k}</dt>
              <dd className={compact ? 'min-w-0 break-all' : undefined}>{v}</dd>
            </div>
          ))}
        </dl>
        {counter && canForget && (
          <button
            type="button"
            className={`${btnSecondary} border-red-300 text-red-700 ${compact ? 'min-h-11 w-full' : ''}`}
            onClick={() => setConfirm({ tabs: hasPendingTabs() })}
          >
            {t.forget}
          </button>
        )}
        <ConfirmDialog
          open={confirm !== null}
          title={t.forgetTitle}
          body={confirm?.tabs ? t.forgetBodyTabs : t.forgetBody}
          confirmLabel={t.forget}
          danger
          onConfirm={() => void forget()}
          onCancel={() => setConfirm(null)}
        />
      </div>
      {standby && <StandbySection />}
    </>
  );
}
