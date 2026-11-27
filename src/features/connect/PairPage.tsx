import { QrCode } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { CameraScanner } from '@/components/mobile/CameraScanner';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { reasonMessage } from '@/lib/api/errors';
import { useApi, useApiControl } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { canScanCamera, deviceHostname, saveDeviceCredentials } from '@/lib/native';
import { looksLikePairQr, parsePairQr } from '@/lib/scanner/pairQr';
import { vi } from '@/locales/vi';
import { usePairDraft } from '@/stores/pairDraft';
import { useSession } from '@/stores/session';
import { cleanCode, formatCode } from './connectModel';
import { ChangeServerButton } from './StatusScreens';

type PairRequest = components['schemas']['PairRequest'];
type PairResponse = components['schemas']['PairResponse'];

/**
 * Thiết bị khách đã có địa chỉ máy chính nhưng chưa có token: nhập mã 6 số hiện trên máy chính,
 * đổi lấy token thiết bị (vỏ giữ qua `saveDeviceCredentials`), rồi sang màn đăng nhập. Điện thoại:
 * mã điền sẵn từ QR vừa quét ở màn kết nối, quét lại được; QR của cửa hàng khác bị từ chối (RF4).
 */
export function PairPage({
  storeName,
  storeId,
  serverUrl,
}: {
  storeName?: string | null;
  /** `store_id` của máy chính (`/health`), để từ chối QR của cửa hàng khác. */
  storeId?: string | null;
  serverUrl: string;
}) {
  const api = useApi();
  const control = useApiControl();
  const mobile = control.mode === 'mobile';
  // Mã đọc từ QR ở màn kết nối (chỉ trong bộ nhớ); dùng một lần.
  const [draft] = useState(() => {
    const d = mobile ? usePairDraft.getState().peek() : null;
    return d && (!storeId || d.storeId === storeId) ? d : null;
  });
  useEffect(() => {
    if (mobile) usePairDraft.getState().clear();
  }, [mobile]);
  const [scanning, setScanning] = useState(false);
  const revoked = useSession((s) => s.deviceRevoked);
  const unknown = useSession((s) => s.deviceUnknown);
  const [code, setCode] = useState(draft?.code ?? '');
  // Ghép lại sau khi bị thu hồi / mất token: giữ tên cũ của thiết bị, không lấy tên máy.
  const [lastName] = useState(() => useSession.getState().lastDeviceName);
  const [name, setName] = useState(lastName ?? '');
  const nameTouched = useRef(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (lastName) return;
    let alive = true;
    deviceHostname()
      .then((h) => {
        if (alive && !nameTouched.current) setName(h);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [lastName]);

  /** Mã QR quét / dán vào: lấy mã 6 số nếu đúng cửa hàng của máy chính này. */
  function applyQr(text: string) {
    const qr = parsePairQr(text);
    if (!qr) {
      setError(vi.mobileConnect.badQr);
      return;
    }
    if (storeId && qr.storeId !== storeId) {
      setError(vi.mobileConnect.otherStore);
      return;
    }
    setError(null);
    setCode(qr.code);
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (code.length !== 6) {
      setError(vi.pair.codeRequired);
      return;
    }
    if (!name.trim()) {
      setError(vi.pair.nameRequired);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const body: PairRequest = { code, name: name.trim(), kind: mobile ? 'mobile' : 'counter' };
      const out = await api.post<PairResponse>('/api/v1/devices/pair', body);
      // Vỏ giữ token để không mất khi xoá dữ liệu WebView; ghi hỏng thì token vẫn còn trong
      // phiên của webview, nên vẫn đăng nhập được.
      await saveDeviceCredentials(out.device_token, out.device_id, out.store_id).catch(() => {});
      useSession.getState().setDevice(out.device_token, out.name);
      control.refreshConnection();
    } catch (err) {
      setError(reasonMessage(err));
      setBusy(false);
    }
  }

  return (
    <div className="pt-safe pb-safe flex h-full min-h-screen items-center justify-center p-4 sm:p-8">
      <form
        onSubmit={(e) => void submit(e)}
        className="w-full max-w-md space-y-3 rounded-lg bg-white p-5 shadow sm:p-6"
      >
        <h1 className="text-lg font-semibold">
          {vi.pair.title(storeName || vi.connect.unknownStore)}
        </h1>
        <p className="text-slate-500">{vi.pair.server(serverUrl)}</p>
        {(revoked || unknown) && (
          <p role="status" className="rounded bg-amber-50 px-3 py-2 text-amber-800">
            {revoked ? vi.pair.revoked : vi.pair.unknown}
          </p>
        )}
        <p className="text-slate-600">{draft ? vi.pair.mobileHint : vi.pair.hint}</p>
        {mobile && canScanCamera() && (
          <button
            type="button"
            className={`${btnSecondary} flex min-h-11 w-full items-center justify-center gap-2`}
            onClick={() => setScanning(true)}
          >
            <QrCode size={18} />
            {vi.pair.scanQr}
          </button>
        )}
        <label className="block">
          <span className="mb-1 block text-slate-600">{vi.pair.code}</span>
          <input
            className={`${inputCls} text-center font-mono text-2xl tracking-widest`}
            inputMode="numeric"
            autoComplete="one-time-code"
            autoFocus={!draft}
            value={formatCode(code)}
            onChange={(e) => {
              // Dán cả chuỗi QR (`posstudio://pair?…`, A9) vào ô mã: lấy mã từ QR.
              if (looksLikePairQr(e.target.value)) applyQr(e.target.value);
              else setCode(cleanCode(e.target.value));
            }}
          />
        </label>
        <label className="block">
          <span className="mb-1 block text-slate-600">{vi.pair.name}</span>
          <input
            className={`${inputCls} min-h-11`}
            value={name}
            maxLength={50}
            onChange={(e) => {
              nameTouched.current = true;
              setName(e.target.value);
            }}
          />
        </label>
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <ChangeServerButton />
          <button type="submit" className={`${btnPrimary} min-h-11`} disabled={busy}>
            {vi.pair.submit}
          </button>
        </div>
      </form>
      {scanning && (
        <CameraScanner
          hint={vi.mobileConnect.scanHint}
          onClose={() => setScanning(false)}
          onCode={(text) => {
            applyQr(text);
            return Promise.resolve('stop');
          }}
        />
      )}
    </div>
  );
}
