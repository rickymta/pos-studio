import { useState } from 'react';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { retryAfterSecs } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import type { LoginOutput } from '@/stores/session';

type LoginRequest = components['schemas']['LoginRequest'];

const t = vi.pos.switchCashier;

/**
 * Đổi thu ngân trong cùng ca (ca gắn với két, không với người): đăng nhập người mới bằng PIN,
 * rồi kết thúc phiên người cũ. Hoá đơn chờ trên thiết bị vẫn giữ nguyên.
 */
export function SwitchCashierDialog({ onClose }: { onClose: () => void }) {
  const api = useApi();
  const [username, setUsername] = useState('');
  const [pin, setPin] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const ready = username.trim() !== '' && pin !== '' && !busy;

  async function submit() {
    if (!ready) return;
    setBusy(true);
    setError(null);
    let out: LoginOutput;
    try {
      const body: LoginRequest = { username: username.trim(), pin };
      out = await api.post<LoginOutput>('/api/v1/auth/login', body);
    } catch (e) {
      const secs = retryAfterSecs(e);
      setError(
        secs !== undefined
          ? vi.login.locked(secs)
          : (e instanceof Error && e.message) || vi.error.unknown,
      );
      setBusy(false);
      return;
    }
    try {
      // Phiên người cũ (token cũ vẫn đang trong session lúc gọi).
      await api.post('/api/v1/auth/logout');
    } catch {
      // Phiên cũ có thể đã hết hạn.
    }
    useSession.getState().setLogin(out);
    onClose();
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={t.title}
      widthClass="w-[24rem]"
      onKeyDown={(e) => {
        if (e.key === 'Enter' && !(e.target instanceof HTMLButtonElement)) {
          e.preventDefault();
          void submit();
        }
      }}
      footer={
        <>
          <button type="button" className={btnSecondary} onClick={onClose}>
            {vi.common.cancel}
          </button>
          <button
            type="button"
            className={btnPrimary}
            disabled={!ready}
            onClick={() => void submit()}
          >
            {t.submit}
          </button>
        </>
      }
    >
      <label className="block space-y-1">
        <span>{vi.login.username}</span>
        <input
          autoFocus
          aria-label={vi.login.username}
          autoComplete="username"
          value={username}
          onChange={(e) => setUsername(e.target.value)}
          className={inputCls}
        />
      </label>
      <label className="mt-3 block space-y-1">
        <span>{vi.login.pin}</span>
        <input
          aria-label={vi.login.pin}
          type="password"
          inputMode="numeric"
          autoComplete="one-time-code"
          value={pin}
          onChange={(e) => setPin(e.target.value)}
          className={inputCls}
        />
      </label>
      {error && (
        <p role="alert" className="mt-2 text-red-600">
          {error}
        </p>
      )}
    </Modal>
  );
}
