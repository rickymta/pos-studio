import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { FormEvent } from 'react';
import { reasonMessage } from '@/lib/api/errors';
import { useApi, useApiControl } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { canPickFiles, pickBackupFile, saveDeviceCredentials } from '@/lib/native';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

type SetupRequest = components['schemas']['SetupRequest'];
type SetupResponse = components['schemas']['SetupResponse'];
type SetupRestoreResponse = components['schemas']['SetupRestoreResponse'];

const input =
  'mt-1 w-full rounded border border-slate-300 bg-white px-3 py-2 outline-none focus:border-blue-500';

/**
 * Máy mới thay máy chính hỏng: khôi phục một gói `.posbak` lên máy chưa thiết lập
 * (`POST /setup/restore`, chỉ loopback). Desktop chọn file bằng hộp thoại; trình duyệt dev gõ
 * đường dẫn. Xong thì lưu token máy chính như sau khi thiết lập.
 */
function RestoreFromBackup() {
  const api = useApi();
  const queryClient = useQueryClient();
  const control = useApiControl();
  const [path, setPath] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function choose() {
    try {
      const picked = await pickBackupFile();
      if (picked) setPath(picked);
    } catch (e) {
      setError(reasonMessage(e));
    }
  }

  async function restore() {
    if (!path.trim()) {
      setError(vi.setup.restorePathRequired);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const out = await api.post<SetupRestoreResponse>('/api/v1/setup/restore', {
        path: path.trim(),
      });
      useSession.getState().setDevice(out.device_token, vi.setup.deviceName);
      await saveDeviceCredentials(out.device_token, out.device_id, out.store_id).catch(() => {});
      control.refreshConnection();
      await queryClient.invalidateQueries({ queryKey: ['health'] });
    } catch (err) {
      setError(reasonMessage(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="w-96 space-y-3 rounded-lg bg-white p-6 shadow">
      <h2 className="text-base font-semibold">{vi.setup.restoreTitle}</h2>
      <p className="text-slate-500">{vi.setup.restoreHint}</p>
      <label className="block">
        {vi.setup.restorePath}
        <input className={input} value={path} onChange={(e) => setPath(e.target.value)} />
      </label>
      {error && (
        <p role="alert" className="text-red-600">
          {error}
        </p>
      )}
      <div className="flex gap-2">
        {canPickFiles() && (
          <button
            type="button"
            onClick={() => void choose()}
            className="rounded border border-slate-300 px-3 py-2 hover:bg-slate-50"
          >
            {vi.setup.restorePick}
          </button>
        )}
        <button
          type="button"
          disabled={busy}
          onClick={() => void restore()}
          className="flex-1 rounded border border-blue-600 py-2 font-medium text-blue-700 hover:bg-blue-50 disabled:opacity-50"
        >
          {busy ? vi.setup.restoring : vi.setup.restoreSubmit}
        </button>
      </div>
    </section>
  );
}

export function SetupPage() {
  const api = useApi();
  const queryClient = useQueryClient();
  const control = useApiControl();
  const [storeName, setStoreName] = useState('');
  const [username, setUsername] = useState('');
  const [displayName, setDisplayName] = useState('');
  const [password, setPassword] = useState('');
  const [again, setAgain] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!storeName.trim() || !username.trim() || !displayName.trim() || !password) {
      setError(vi.setup.required);
      return;
    }
    if (password !== again) {
      setError(vi.setup.mismatch);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const body: SetupRequest = {
        store_name: storeName.trim(),
        owner_username: username.trim(),
        owner_display_name: displayName.trim(),
        owner_password: password,
        device_name: vi.setup.deviceName,
      };
      const out = await api.post<SetupResponse>('/api/v1/setup', body);
      useSession.getState().setDevice(out.device_token, vi.setup.deviceName);
      // Vỏ giữ token máy chính (`device.json`); phải ghi xong trước khi đọc lại kết nối, nếu không
      // vỏ thấy thiếu token sẽ cấp token mới. Ghi hỏng thì vỏ cấp lại token cho đúng thiết bị này
      // và `loadConnection` nạp token đó, nên không chặn người dùng.
      await saveDeviceCredentials(out.device_token, out.device_id, out.store_id).catch(() => {});
      control.refreshConnection();
      await queryClient.invalidateQueries({ queryKey: ['health'] });
    } catch (err) {
      setError((err instanceof Error && err.message) || vi.error.unknown);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="flex h-full flex-wrap items-center justify-center gap-6 p-4">
      <form
        onSubmit={(e) => void submit(e)}
        className="w-96 space-y-3 rounded-lg bg-white p-6 shadow"
      >
        <h1 className="text-lg font-semibold">{vi.setup.title}</h1>
        <label className="block">
          {vi.setup.storeName}
          <input
            className={input}
            value={storeName}
            onChange={(e) => setStoreName(e.target.value)}
          />
        </label>
        <label className="block">
          {vi.setup.username}
          <input
            className={input}
            autoComplete="username"
            value={username}
            onChange={(e) => setUsername(e.target.value)}
          />
        </label>
        <label className="block">
          {vi.setup.displayName}
          <input
            className={input}
            value={displayName}
            onChange={(e) => setDisplayName(e.target.value)}
          />
        </label>
        <label className="block">
          {vi.setup.password}
          <input
            className={input}
            type="password"
            autoComplete="new-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
          />
        </label>
        <label className="block">
          {vi.setup.passwordAgain}
          <input
            className={input}
            type="password"
            autoComplete="new-password"
            value={again}
            onChange={(e) => setAgain(e.target.value)}
          />
        </label>
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
        <button
          type="submit"
          disabled={busy}
          className="w-full rounded bg-blue-600 py-2 font-medium text-white hover:bg-blue-700 disabled:opacity-50"
        >
          {vi.setup.submit}
        </button>
      </form>
      <RestoreFromBackup />
    </div>
  );
}
