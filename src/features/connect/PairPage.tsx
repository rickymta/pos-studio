import { useEffect, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { btnPrimary, inputCls } from '@/components/styles';
import { reasonMessage } from '@/lib/api/errors';
import { useApi, useApiControl } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { deviceHostname, saveDeviceCredentials } from '@/lib/native';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { cleanCode, formatCode } from './connectModel';
import { ChangeServerButton } from './StatusScreens';

type PairRequest = components['schemas']['PairRequest'];
type PairResponse = components['schemas']['PairResponse'];

/**
 * Quầy phụ đã có địa chỉ máy chính nhưng chưa có token: nhập mã 6 số hiện trên máy chính, đổi lấy
 * token thiết bị (vỏ giữ qua `saveDeviceCredentials`), rồi sang màn đăng nhập.
 */
export function PairPage({
  storeName,
  serverUrl,
}: {
  storeName?: string | null;
  serverUrl: string;
}) {
  const api = useApi();
  const control = useApiControl();
  const revoked = useSession((s) => s.deviceRevoked);
  const unknown = useSession((s) => s.deviceUnknown);
  const [code, setCode] = useState('');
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
      const body: PairRequest = { code, name: name.trim(), kind: 'counter' };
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
    <div className="flex h-full min-h-screen items-center justify-center p-8">
      <form
        onSubmit={(e) => void submit(e)}
        className="w-[28rem] space-y-3 rounded-lg bg-white p-6 shadow"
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
        <p className="text-slate-600">{vi.pair.hint}</p>
        <label className="block">
          <span className="mb-1 block text-slate-600">{vi.pair.code}</span>
          <input
            className={`${inputCls} text-center font-mono text-2xl tracking-widest`}
            inputMode="numeric"
            autoComplete="one-time-code"
            autoFocus
            value={formatCode(code)}
            onChange={(e) => setCode(cleanCode(e.target.value))}
          />
        </label>
        <label className="block">
          <span className="mb-1 block text-slate-600">{vi.pair.name}</span>
          <input
            className={inputCls}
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
        <div className="flex items-center justify-between gap-2">
          <ChangeServerButton />
          <button type="submit" className={btnPrimary} disabled={busy}>
            {vi.pair.submit}
          </button>
        </div>
      </form>
    </div>
  );
}
