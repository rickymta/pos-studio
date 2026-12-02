import { QrCode } from 'lucide-react';
import { useState } from 'react';
import type { FormEvent } from 'react';
import { CameraScanner } from '@/components/mobile/CameraScanner';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { useApiControl } from '@/lib/api/hooks';
import { canScanCamera, getConnection, isClientMode, setMode } from '@/lib/native';
import { looksLikePairQr, parsePairQr } from '@/lib/scanner/pairQr';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { checkServer } from './checkServer';
import { normalizeServerInput } from './connectModel';
import { noteEpoch } from './epochFence';
import { verifyServer } from './verifyServer';

const t = vi.connect;

/** Mỗi địa chỉ được chờ tối đa từng này (QR có nhiều IP, chỉ một IP tới được). */
const CHECK_TIMEOUT_MS = 3000;

/**
 * Vì sao không đổi được, xếp theo mức liên quan khi **không** địa chỉ nào dùng được: máy giả mạo
 * (cùng cửa hàng nhưng không chứng minh được) > khác phiên bản > máy chính cũ > cửa hàng khác > chưa
 * thiết lập > không tới được.
 */
type Miss = 'spoof' | 'incompatible' | 'stale' | 'other-store' | 'not-setup' | 'unreachable';
const RANK: Record<Miss, number> = {
  spoof: 5,
  incompatible: 4,
  stale: 3,
  'other-store': 2,
  'not-setup': 1,
  unreachable: 0,
};
const MESSAGE: Record<Miss, string> = {
  spoof: t.changeAddressSpoof,
  incompatible: vi.incompatible.title,
  stale: t.staleServer,
  'other-store': t.changeAddressOtherStore,
  'not-setup': t.notSetUp,
  unreachable: vi.mobileConnect.unreachable,
};

/**
 * "Đổi địa chỉ máy chính (giữ ghép nối)" cho quầy phụ và điện thoại (V20, đóng một phần A8):
 * nhập IP:cổng (điện thoại: cả quét QR ghép nối của máy chính mới, lấy các địa chỉ trong đó) →
 * `checkServer` (cùng `store_id`, kỷ nguyên ≥ đã thấy) → `verifyServer` (máy mới chứng minh biết
 * token của thiết bị này) → `setMode(mode, url)` (vỏ giữ `device.json`) → nối lại.
 */
export function ChangeAddressDialog({ onClose }: { onClose: () => void }) {
  const control = useApiControl();
  const camera = canScanCamera();
  const [input, setInput] = useState('');
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function tryUrls(urls: string[], qrStore?: string) {
    setBusy(true);
    setError(null);
    try {
      const conn = await getConnection();
      const mode = conn.mode;
      if (
        (mode !== 'counter' && mode !== 'mobile') ||
        !conn.device_id ||
        !conn.device_token ||
        !conn.store_id
      ) {
        setError(t.changeAddressNoDevice);
        return;
      }
      if (qrStore !== undefined && qrStore !== conn.store_id) {
        setError(t.changeAddressOtherStore);
        return;
      }
      let miss: Miss = 'unreachable';
      const note = (m: Miss) => {
        if (RANK[m] > RANK[miss]) miss = m;
      };
      for (const url of urls) {
        const r = await checkServer(url, { timeoutMs: CHECK_TIMEOUT_MS });
        if (r.kind !== 'ok') {
          note(r.kind);
          continue;
        }
        if (r.health.store_id !== conn.store_id) {
          note('other-store');
          continue;
        }
        if (!(await verifyServer(url, conn.device_id, conn.device_token))) {
          note('spoof');
          continue;
        }
        noteEpoch(r.health.store_id, r.health.main_epoch);
        try {
          await setMode(mode, url);
        } catch {
          setError(t.invalidUrl);
          return;
        }
        toast.success(t.changeAddressDone);
        onClose();
        control.refreshConnection();
        return;
      }
      setError(MESSAGE[miss]);
    } catch {
      setError(vi.error.unknown);
    } finally {
      setBusy(false);
    }
  }

  function applyText(text: string) {
    if (looksLikePairQr(text)) {
      const qr = parsePairQr(text);
      if (!qr) {
        setError(vi.mobileConnect.badQr);
        return;
      }
      void tryUrls(qr.urls, qr.storeId);
      return;
    }
    const url = normalizeServerInput(text);
    if (!url) {
      setError(t.invalidUrl);
      return;
    }
    void tryUrls([url]);
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    applyText(input);
  }

  return (
    <Modal
      open
      title={t.changeAddressTitle}
      onClose={() => !busy && onClose()}
      footer={
        <>
          <button type="button" className={btnSecondary} disabled={busy} onClick={onClose}>
            {vi.common.cancel}
          </button>
          <button
            type="button"
            className={btnPrimary}
            disabled={busy || !input.trim()}
            onClick={() => applyText(input)}
          >
            {busy ? t.checking : t.changeAddressSubmit}
          </button>
        </>
      }
    >
      <form id="change-address" onSubmit={submit} className="space-y-3">
        <p className="text-slate-600">{t.changeAddressHint}</p>
        {camera && (
          <button
            type="button"
            disabled={busy}
            onClick={() => {
              setError(null);
              setScanning(true);
            }}
            className={`${btnSecondary} flex min-h-11 w-full items-center justify-center gap-2`}
          >
            <QrCode size={18} />
            {t.changeAddressScan}
          </button>
        )}
        <label className="block">
          <span className="mb-1 block font-medium">{t.changeAddressLabel}</span>
          <input
            className={`${inputCls} min-h-11`}
            value={input}
            inputMode="url"
            placeholder={t.manualPlaceholder}
            autoFocus={!camera}
            disabled={busy}
            onChange={(e) => setInput(e.target.value)}
          />
        </label>
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
      </form>
      {scanning && (
        <CameraScanner
          hint={vi.mobileConnect.scanHint}
          onClose={() => setScanning(false)}
          onCode={(text) => {
            setScanning(false);
            applyText(text);
            return Promise.resolve('stop');
          }}
        />
      )}
    </Modal>
  );
}

/** Nút mở `ChangeAddressDialog` (chỉ thiết bị khách). */
export function ChangeAddressButton({ className }: { className: string }) {
  const control = useApiControl();
  const [open, setOpen] = useState(false);
  if (!isClientMode(control.mode)) return null;
  return (
    <>
      <button type="button" className={className} onClick={() => setOpen(true)}>
        {t.changeAddress}
      </button>
      {open && <ChangeAddressDialog onClose={() => setOpen(false)} />}
    </>
  );
}
