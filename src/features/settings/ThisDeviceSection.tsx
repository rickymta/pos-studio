import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { btnSecondary } from '@/components/styles';
import { freshPosState, POS_STORAGE_KEY, usePosStore } from '@/features/pos/posStore';
import { APP_VERSION } from '@/lib/api/client';
import { useApi, useApiControl, useBaseUrl } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { forgetServer, isClientMode } from '@/lib/native';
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
 * (`pos.tabs.v1`, vì chứa id hàng của cửa hàng cũ, N21) và phiên, về màn chọn chế độ.
 */
export function ThisDeviceSection() {
  const api = useApi();
  const control = useApiControl();
  const baseUrl = useBaseUrl();
  const sessionToken = useSession((s) => s.sessionToken);
  const canForget = useSession((s) => s.can('system.devices'));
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

  return (
    <div className="max-w-lg space-y-3 rounded-lg bg-white p-5 shadow-sm">
      <dl className="grid grid-cols-[10rem_1fr] gap-y-1">
        {rows.map(([k, v]) => (
          <div key={k} className="contents">
            <dt className="text-slate-500">{k}</dt>
            <dd>{v}</dd>
          </div>
        ))}
      </dl>
      {counter && canForget && (
        <button
          type="button"
          className={`${btnSecondary} border-red-300 text-red-700`}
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
  );
}
