import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary } from '@/components/styles';
import { formatCode } from '@/features/connect/connectModel';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';
import { countdown, newlyPaired, pairedMarks } from './devicesModel';
import type { Device, PairingCode } from './devicesModel';

type PairingCodeRequest = components['schemas']['PairingCodeRequest'];

const t = vi.devices;

interface AddDeviceDialogProps {
  /** Ghép lại vào thiết bị này (giữ `device_id`, N2). */
  replace?: { id: string; name: string };
  /** Danh sách thiết bị hiện tại (được `device.changed` làm mới). */
  devices: readonly Device[] | undefined;
  onClose: () => void;
  /** Thiết bị đã ghép nối xong bằng mã này. */
  onPaired: (d: Device) => void;
}

/**
 * Tạo mã ghép nối khi mở: mã cỡ lớn, đếm ngược tới `expires_at`, địa chỉ LAN để nhập tay trên
 * quầy. Đóng hộp thì huỷ mã; thiết bị mới xuất hiện trong danh sách thì báo `onPaired`.
 */
export function AddDeviceDialog({ replace, devices, onClose, onPaired }: AddDeviceDialogProps) {
  const api = useApi();
  const qc = useQueryClient();
  const [code, setCode] = useState<PairingCode | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(true);
  const [now, setNow] = useState(() => Date.now());
  /** Ảnh chụp danh sách lúc tạo mã, để nhận ra thiết bị vừa ghép. */
  const before = useRef<Map<string, string> | null>(null);
  const devicesRef = useRef(devices);
  useEffect(() => {
    devicesRef.current = devices;
  }, [devices]);
  const round = useRef(0);
  const replaceId = replace?.id ?? null;

  /** Tạo mã (mã mới huỷ mã cũ trên máy chính); chỉ nhận kết quả của lượt gần nhất. */
  const issue = useCallback(() => {
    const my = ++round.current;
    const body: PairingCodeRequest = { replace_device_id: replaceId };
    return api.post<PairingCode>('/api/v1/devices/pairing-codes', body).then(
      (out) => {
        if (my !== round.current) return;
        before.current = devicesRef.current ? pairedMarks(devicesRef.current) : null;
        setCode(out);
        setNow(Date.now());
        setBusy(false);
      },
      (e: unknown) => {
        if (my !== round.current) return;
        setError(errorMessage(e));
        setBusy(false);
      },
    );
  }, [api, replaceId]);

  useEffect(() => {
    void issue();
  }, [issue]);

  function reissue() {
    setBusy(true);
    setError(null);
    void issue();
  }

  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);

  // Danh sách thiết bị đổi (sự kiện `device.changed`): có thiết bị vừa ghép nối thì xong.
  useEffect(() => {
    if (!code || !devices) return;
    if (!before.current) {
      before.current = pairedMarks(devices);
      return;
    }
    const d = newlyPaired(before.current, devices);
    if (d && (!replace || d.id === replace.id)) onPaired(d);
  }, [code, devices, replace, onPaired]);

  function close() {
    round.current++;
    // Mã chưa dùng thì huỷ, để không ai ghép được sau khi chủ đã đóng hộp.
    if (code) {
      api
        .del('/api/v1/devices/pairing-codes/current')
        .catch(() => {})
        .finally(() => void qc.invalidateQueries({ queryKey: ['devices'] }));
    }
    onClose();
  }

  const left = code ? countdown(code.expires_at, now) : null;
  const expired = left !== null && left.secs === 0;

  return (
    <Modal
      open
      onClose={close}
      title={replace ? t.repairTitle(replace.name) : t.addTitle}
      widthClass="w-[30rem]"
      footer={
        <button type="button" className={btnSecondary} onClick={close}>
          {vi.catalog.common.close}
        </button>
      }
    >
      <div className="space-y-4">
        {error && (
          <div role="alert" className="space-y-2">
            <p className="text-red-600">{error}</p>
            <button type="button" className={btnPrimary} onClick={reissue}>
              {vi.common.retry}
            </button>
          </div>
        )}
        {!code && busy && !error && <p className="text-slate-500">{t.creating}</p>}
        {code && (
          <section className="space-y-1 text-center">
            <div className="text-slate-600">{t.codeLabel}</div>
            <div
              aria-label={t.codeLabel}
              className={`font-mono text-5xl font-bold tracking-widest ${
                expired ? 'text-slate-300 line-through' : 'text-blue-700'
              }`}
            >
              {formatCode(code.code)}
            </div>
            {expired ? (
              <div className="space-y-2">
                <p role="alert" className="font-medium text-red-600">
                  {t.expired}
                </p>
                <button type="button" className={btnPrimary} disabled={busy} onClick={reissue}>
                  {t.newCode}
                </button>
              </div>
            ) : (
              <p className="text-slate-500 tabular-nums">{t.expiresIn(left!.text)}</p>
            )}
            <p className="text-slate-500">{t.codeHint}</p>
          </section>
        )}
        {code && (
          <section>
            <h3 className="font-medium">{t.addresses}</h3>
            {code.addresses.length === 0 ? (
              <p className="text-slate-500">{t.noAddresses}</p>
            ) : (
              <ul className="font-mono">
                {code.addresses.map((a) => (
                  <li key={a}>{a}</li>
                ))}
              </ul>
            )}
          </section>
        )}
        <ol className="list-decimal space-y-1 pl-5 text-slate-600">
          {t.steps.map((s) => (
            <li key={s}>{s}</li>
          ))}
        </ol>
      </div>
    </Modal>
  );
}
