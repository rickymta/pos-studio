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
 * Tạo mã ghép nối khi mở: mã cỡ lớn kèm mã QR cho điện thoại quét (A9), đếm ngược tới
 * `expires_at`, địa chỉ LAN để nhập tay trên quầy. Mã hết hạn thì ẩn QR. Đóng hộp thì huỷ mã;
 * thiết bị mới xuất hiện trong danh sách thì báo `onPaired`.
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
  /** Lượt cấp mã gần nhất; đóng hộp cũng tăng để bỏ kết quả đang chờ. */
  const round = useRef(0);
  /**
   * Hàng đợi tuần tự của việc cấp / huỷ mã: máy chính chỉ giữ mã mới nhất, nên hai request cấp mã
   * chạy song song (StrictMode, bấm "Tạo mã mới" liên tiếp) có thể để lại mã khác mã đang hiện.
   */
  const queue = useRef<Promise<void>>(Promise.resolve());
  /** Đã gửi yêu cầu cấp mã mà chưa huỷ / chưa dùng: đóng hộp thì phải huỷ. */
  const live = useRef(false);
  const replaceId = replace?.id ?? null;

  const enqueue = useCallback((op: () => Promise<void>) => {
    const next = queue.current.then(op).catch(() => {});
    queue.current = next;
    return next;
  }, []);

  /** Tạo mã (mã mới huỷ mã cũ trên máy chính); chỉ nhận kết quả của lượt gần nhất. */
  const issue = useCallback(() => {
    const my = ++round.current;
    return enqueue(async () => {
      // Đã có lượt mới hơn hoặc hộp đã đóng trước khi tới lượt: không xin mã nữa.
      if (my !== round.current) return;
      const body: PairingCodeRequest = { replace_device_id: replaceId };
      live.current = true;
      try {
        const out = await api.post<PairingCode>('/api/v1/devices/pairing-codes', body);
        if (my !== round.current) return;
        before.current = devicesRef.current ? pairedMarks(devicesRef.current) : null;
        setCode(out);
        setNow(Date.now());
        setBusy(false);
      } catch (e: unknown) {
        if (my !== round.current) return;
        setError(errorMessage(e));
        setBusy(false);
      }
    });
  }, [api, enqueue, replaceId]);

  /**
   * Huỷ mã trên máy chính nếu đã xin: xếp sau request cấp mã đang chạy, nên kể cả khi đóng hộp
   * trước khi máy chính trả mã thì mã đó cũng bị huỷ.
   */
  const cancel = useCallback(() => {
    round.current++;
    void enqueue(async () => {
      if (!live.current) return;
      live.current = false;
      await api.del('/api/v1/devices/pairing-codes/current').catch(() => {});
      void qc.invalidateQueries({ queryKey: ['devices'] });
    });
  }, [api, enqueue, qc]);

  useEffect(() => {
    void issue();
    // Gỡ hộp (đóng, đổi trang) thì huỷ mã chưa dùng.
    return cancel;
  }, [issue, cancel]);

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
    if (d && (!replace || d.id === replace.id)) {
      // Mã đã dùng: không cần huỷ.
      live.current = false;
      onPaired(d);
    }
  }, [code, devices, replace, onPaired]);

  function close() {
    // Mã chưa dùng thì huỷ, để không ai ghép được sau khi chủ đã đóng hộp.
    cancel();
    onClose();
  }

  const left = code ? countdown(code.expires_at, now) : null;
  const expired = left !== null && left.secs === 0;

  return (
    <Modal
      open
      onClose={close}
      title={replace ? t.repairTitle(replace.name) : t.addTitle}
      widthClass="w-[36rem]"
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
          <section className="flex flex-col items-center gap-4 sm:flex-row sm:justify-center">
            {!expired && (
              <img
                src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(code.qr_svg)}`}
                alt={t.qrAlt}
                className="h-44 w-44 shrink-0 rounded border border-slate-200 bg-white p-2"
              />
            )}
            <div className="space-y-1 text-center">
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
            </div>
          </section>
        )}
        {code && !expired && <p className="text-center text-slate-600">{t.qrHint}</p>}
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
