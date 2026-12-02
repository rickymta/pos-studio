import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import type { FormEvent } from 'react';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { ChangeAddressButton } from '@/features/connect/ChangeAddressDialog';
import { retryAfterSecs } from '@/lib/api/errors';
import { useApi, useApiControl } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { clearDeviceCredentials, isClientMode } from '@/lib/native';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import type { LoginOutput } from '@/stores/session';

type LoginRequest = components['schemas']['LoginRequest'];
type Health = components['schemas']['HealthResponse'];

const input =
  'mt-1 min-h-11 w-full rounded border border-slate-300 bg-white px-3 py-2 outline-none focus:border-blue-500';

/** Tên đăng nhập gần nhất trên điện thoại (không phải bí mật, A19). */
export const LAST_USERNAME_KEY = 'pos.lastUsername';

function lastUsername(): string {
  try {
    return localStorage.getItem(LAST_USERNAME_KEY) ?? '';
  } catch {
    return '';
  }
}

/**
 * Quầy phụ bỏ token thiết bị đang có để ghép nối lại (vd. máy chính đã thay, hay chủ đã ghép
 * thiết bị này sang máy khác): về màn ghép nối, ở đó đổi được máy chính. Token chỉ bị bỏ ở thiết
 * bị này; dòng thiết bị trên máy chính giữ nguyên (chủ "Ghép lại" vào đúng dòng đó).
 */
async function releaseDevice(refreshConnection: () => void): Promise<void> {
  await clearDeviceCredentials().catch(() => {});
  useSession.getState().releaseDevice();
  refreshConnection();
}

export function LoginPage() {
  const api = useApi();
  const control = useApiControl();
  const counter = isClientMode(control.mode);
  // Điện thoại: mặc định đăng nhập bằng PIN và điền sẵn tên đăng nhập gần nhất (spec 9.3, A19).
  const mobile = control.mode === 'mobile';
  const [confirmRepair, setConfirmRepair] = useState(false);
  const deviceName = useSession((s) => s.deviceName);
  const health = useQuery({
    queryKey: ['health'],
    queryFn: () => api.get<Health>('/api/v1/health'),
  });
  const [username, setUsername] = useState(() => (mobile ? lastUsername() : ''));
  const [secret, setSecret] = useState('');
  const [usePin, setUsePin] = useState(mobile);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const body: LoginRequest = usePin
        ? { username: username.trim(), pin: secret }
        : { username: username.trim(), password: secret };
      const out = await api.post<LoginOutput>('/api/v1/auth/login', body);
      if (mobile) {
        try {
          localStorage.setItem(LAST_USERNAME_KEY, username.trim());
        } catch {
          // Không nhớ được tên: lần sau gõ lại.
        }
      }
      useSession.getState().setLogin(out);
    } catch (err) {
      const secs = retryAfterSecs(err);
      setError(
        secs !== undefined
          ? vi.login.locked(secs)
          : (err instanceof Error && err.message) || vi.error.unknown,
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="pt-safe pb-safe flex h-full items-center justify-center p-4">
      <form
        onSubmit={(e) => void submit(e)}
        className="w-full max-w-sm space-y-3 rounded-lg bg-white p-5 shadow sm:p-6"
      >
        {counter ? (
          <>
            <h1 className="text-lg font-semibold">{deviceName ?? vi.app.name}</h1>
            {health.data?.store_name && (
              <p className="text-slate-500">{vi.login.mainServer(health.data.store_name)}</p>
            )}
          </>
        ) : (
          <h1 className="text-lg font-semibold">{health.data?.store_name ?? vi.app.name}</h1>
        )}
        <h2 className="text-slate-500">{vi.login.title}</h2>
        <label className="block">
          {vi.login.username}
          <input
            className={input}
            autoComplete="username"
            autoCapitalize="off"
            autoFocus={!username}
            value={username}
            onChange={(e) => setUsername(e.target.value)}
          />
        </label>
        <label className="block">
          {usePin ? vi.login.pin : vi.login.password}
          <input
            className={input}
            type="password"
            inputMode={usePin ? 'numeric' : undefined}
            autoComplete={usePin ? 'one-time-code' : 'current-password'}
            autoFocus={username !== ''}
            value={secret}
            onChange={(e) => setSecret(e.target.value)}
          />
        </label>
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
        <button
          type="submit"
          disabled={busy || !username.trim() || !secret}
          className="min-h-11 w-full rounded bg-blue-600 py-2 font-medium text-white hover:bg-blue-700 disabled:opacity-50"
        >
          {vi.login.submit}
        </button>
        <button
          type="button"
          className="min-h-11 w-full text-blue-600 hover:underline"
          onClick={() => {
            setUsePin(!usePin);
            setSecret('');
            setError(null);
          }}
        >
          {usePin ? vi.login.usePassword : vi.login.usePin}
        </button>
        {counter && (
          <ChangeAddressButton className="min-h-11 w-full text-slate-500 hover:underline" />
        )}
        {counter && (
          <button
            type="button"
            className="min-h-11 w-full text-slate-500 hover:underline"
            onClick={() => setConfirmRepair(true)}
          >
            {vi.login.repair}
          </button>
        )}
      </form>
      <ConfirmDialog
        open={confirmRepair}
        title={vi.login.repairTitle}
        body={vi.login.repairConfirm}
        confirmLabel={vi.login.repairSubmit}
        danger
        onConfirm={() => {
          setConfirmRepair(false);
          void releaseDevice(control.refreshConnection);
        }}
        onCancel={() => setConfirmRepair(false)}
      />
    </div>
  );
}
