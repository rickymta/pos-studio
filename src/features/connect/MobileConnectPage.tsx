import { QrCode } from 'lucide-react';
import { useState } from 'react';
import { CameraScanner } from '@/components/mobile/CameraScanner';
import { ManualCodeInput } from '@/components/mobile/ManualCodeInput';
import { apiVersion } from '@/lib/api/client';
import { canScanCamera, setMode } from '@/lib/native';
import { parsePairQr } from '@/lib/scanner/pairQr';
import { vi } from '@/locales/vi';
import { usePairDraft } from '@/stores/pairDraft';
import { useSession } from '@/stores/session';
import { checkServer } from './checkServer';
import { normalizeServerInput } from './connectModel';
import { IncompatiblePage } from './IncompatiblePage';

/** Mỗi địa chỉ trong QR được chờ tối đa từng này (máy chính có nhiều IP, chỉ một IP tới được). */
export const CHECK_TIMEOUT_MS = 3000;

const t = vi.mobileConnect;

type Target = { urls: string[]; storeId?: string; code?: string };

/**
 * Vì sao một địa chỉ không dùng được, xếp theo mức liên quan khi **không** địa chỉ nào dùng được:
 * khác phiên bản (nhiều khả năng đúng máy chính, cần cập nhật) > máy chính cũ (V12) > cửa hàng
 * khác > máy chưa thiết lập > không tới được.
 */
type Miss =
  | { kind: 'incompatible'; server: string; serverApp?: string }
  | { kind: 'stale' }
  | { kind: 'other-store' }
  | { kind: 'not-setup' }
  | { kind: 'unreachable' };

const MISS_RANK: Record<Miss['kind'], number> = {
  incompatible: 4,
  stale: 3,
  'other-store': 2,
  'not-setup': 1,
  unreachable: 0,
};

/**
 * Màn đầu tiên của điện thoại (chưa có máy chính): quét QR trên hộp "Thêm thiết bị" của máy chính,
 * hoặc nhập địa chỉ (ô này nhận cả chuỗi QR dán vào, A9). QR chỉ được nhận khi `/health` của một
 * địa chỉ trong QR trả đúng `store_id` của QR (RF4); khi đó mã 6 số được giữ trong bộ nhớ cho màn
 * ghép nối kế tiếp.
 */
export function MobileConnectPage({ onDone }: { onDone: () => void }) {
  const camera = canScanCamera();
  const [scanning, setScanning] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [incompatible, setIncompatible] = useState<{
    target: Target;
    server: string;
    serverApp?: string;
  } | null>(null);

  async function connect(target: Target) {
    setBusy(true);
    setError(null);
    setIncompatible(null);
    try {
      // Thử hết các địa chỉ của QR (máy chính có nhiều IP; một IP có thể là máy khác trong LAN)
      // rồi mới báo lỗi liên quan nhất.
      let miss: Miss = { kind: 'unreachable' };
      const note = (m: Miss) => {
        if (MISS_RANK[m.kind] > MISS_RANK[miss.kind]) miss = m;
      };
      for (const url of target.urls) {
        const r = await checkServer(url, { timeoutMs: CHECK_TIMEOUT_MS });
        if (r.kind !== 'ok') {
          note(r);
          continue;
        }
        if (target.storeId !== undefined && r.health.store_id !== target.storeId) {
          note({ kind: 'other-store' });
          continue;
        }
        // Thiết bị khách phải ghép nối riêng: bỏ token cũ trong bộ nhớ.
        useSession.getState().clearDevice();
        if (target.code && target.storeId) usePairDraft.getState().set(target.code, target.storeId);
        try {
          await setMode('mobile', url);
        } catch {
          usePairDraft.getState().clear();
          setError(vi.connect.invalidUrl);
          return;
        }
        onDone();
        return;
      }
      const m = miss as Miss;
      if (m.kind === 'incompatible') {
        setIncompatible({ target, server: m.server, serverApp: m.serverApp });
      } else {
        setError(
          m.kind === 'other-store'
            ? t.otherStore
            : m.kind === 'stale'
              ? vi.connect.staleServer
              : m.kind === 'not-setup'
                ? vi.connect.notSetUp
                : t.unreachable,
        );
      }
    } finally {
      setBusy(false);
    }
  }

  function connectQr(text: string) {
    const qr = parsePairQr(text);
    if (!qr) {
      setError(t.badQr);
      return;
    }
    void connect({ urls: qr.urls, storeId: qr.storeId, code: qr.code });
  }

  function connectAddress(text: string) {
    const url = normalizeServerInput(text);
    if (!url) {
      setError(vi.connect.invalidUrl);
      return;
    }
    void connect({ urls: [url] });
  }

  if (incompatible) {
    return (
      <IncompatiblePage
        server={incompatible.server}
        serverApp={incompatible.serverApp}
        client={apiVersion()}
        onRetry={() => void connect(incompatible.target)}
        onBack={() => setIncompatible(null)}
      />
    );
  }

  return (
    <div className="pt-safe pb-safe flex min-h-full items-center justify-center p-4">
      <div className="w-full max-w-md space-y-4 rounded-lg bg-white p-5 shadow">
        <h1 className="text-lg font-semibold">{t.title}</h1>
        <p className="text-slate-600">{t.hint}</p>
        {camera && (
          <>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                setError(null);
                setScanning(true);
              }}
              className="flex min-h-14 w-full items-center justify-center gap-2 rounded-lg bg-blue-600 text-base font-medium text-white hover:bg-blue-700 disabled:opacity-50"
            >
              <QrCode size={22} />
              {t.scanQr}
            </button>
            <p className="text-center text-slate-400">{t.or}</p>
          </>
        )}
        <div className="space-y-1">
          <span className="block font-medium">{t.manualLabel}</span>
          <ManualCodeInput
            label={t.manualLabel}
            placeholder={t.manualPlaceholder}
            submitLabel={t.connect}
            inputMode="url"
            clearOnSubmit={false}
            disabled={busy}
            autoFocus={!camera}
            onCode={connectAddress}
            onQr={connectQr}
          />
          <span className="block text-slate-500">{t.manualHint}</span>
        </div>
        {busy && <p className="text-slate-500">{t.checking}</p>}
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
      </div>
      {scanning && (
        <CameraScanner
          hint={t.scanHint}
          onClose={() => setScanning(false)}
          onCode={(text) => {
            connectQr(text);
            return Promise.resolve('stop');
          }}
        />
      )}
    </div>
  );
}
