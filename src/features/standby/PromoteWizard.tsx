import { TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { promoteStandby } from '@/lib/native';
import type { ConnectionInfo, StandbyInfo } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import {
  formatInstant,
  promoteBlockers,
  promoteErrorMessage,
  storeNameMatches,
} from './standbyModel';

const t = vi.promote;

type Step = 'info' | 'confirm' | 'running';

/**
 * Nâng máy dự phòng này làm máy chính (V11, hai bước). Bước 1: dữ liệu của bản sao tới lúc nào,
 * cảnh báo chỉ nâng khi máy chính đã hỏng / đã tắt. Bước 2: gõ đúng tên cửa hàng + tài khoản chủ
 * (kiểm trên bản sao) → `promoteStandby`. Xong: bỏ phiên cũ, nạp token (nay là token máy chính) và
 * gọi `onPromoted` để đọc lại kết nối (nay là máy chính) → màn đăng nhập.
 */
export function PromoteWizard({
  info,
  onClose,
  onPromoted,
}: {
  info: StandbyInfo;
  onClose: () => void;
  onPromoted: (conn: ConnectionInfo) => void;
}) {
  const [step, setStep] = useState<Step>('info');
  const [store, setStore] = useState('');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);

  const replica = info.replica;
  const check = promoteBlockers(info);
  const until = replica ? formatInstant(replica.applied_at) : '';
  const storeName = replica?.store_name ?? '';
  const ready = storeNameMatches(store, storeName) && username.trim() !== '' && password !== '';

  async function run() {
    setStep('running');
    setError(null);
    try {
      const conn = await promoteStandby(username.trim(), password, store);
      useSession.getState().clearSession();
      if (conn.device_token) useSession.getState().setDevice(conn.device_token);
      toast.success(t.done);
      onPromoted(conn);
    } catch (e) {
      setError(promoteErrorMessage(e));
      setStep('confirm');
    }
  }

  const footer =
    step === 'info' ? (
      <>
        <button type="button" className={btnSecondary} onClick={onClose}>
          {vi.common.cancel}
        </button>
        <button
          type="button"
          className={btnPrimary}
          disabled={!check.canPromote}
          onClick={() => setStep('confirm')}
        >
          {t.next}
        </button>
      </>
    ) : step === 'confirm' ? (
      <>
        <button type="button" className={btnSecondary} onClick={() => setStep('info')}>
          {t.back}
        </button>
        <button
          type="button"
          className="rounded bg-red-600 px-4 py-1.5 font-medium text-white hover:bg-red-700 disabled:opacity-50"
          disabled={!ready}
          onClick={() => void run()}
        >
          {t.submit}
        </button>
      </>
    ) : null;

  return (
    <Modal open title={t.title} onClose={() => step !== 'running' && onClose()} footer={footer}>
      <div className="space-y-3">
        {step === 'info' && (
          <>
            {check.block ? (
              <p role="alert" className="text-red-600">
                {check.block}
              </p>
            ) : (
              <>
                {replica?.promoted && (
                  <p role="note" className="rounded bg-sky-50 p-3 text-sky-800">
                    {t.resume}
                  </p>
                )}
                <p className="font-medium">{t.dataUntil(until)}</p>
                <p role="note" className="rounded bg-amber-50 p-3 text-amber-800">
                  {t.warning(until)}
                </p>
              </>
            )}
            {check.warnings.map((w) => (
              <p
                key={w}
                role="alert"
                className="flex items-start gap-2 rounded bg-red-50 p-2 text-red-700"
              >
                <TriangleAlert size={16} className="mt-0.5 shrink-0" />
                {w}
              </p>
            ))}
          </>
        )}
        {step !== 'info' && (
          <>
            <label className="block">
              <span className="mb-1 block text-slate-600">{t.typeStore(storeName)}</span>
              <input
                className={inputCls}
                aria-label={t.storeName}
                value={store}
                disabled={step === 'running'}
                autoFocus
                onChange={(e) => setStore(e.target.value)}
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-slate-600">{t.username}</span>
              <input
                className={inputCls}
                autoComplete="username"
                autoCapitalize="off"
                value={username}
                disabled={step === 'running'}
                onChange={(e) => setUsername(e.target.value)}
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-slate-600">{t.password}</span>
              <input
                className={inputCls}
                type="password"
                autoComplete="current-password"
                value={password}
                disabled={step === 'running'}
                onChange={(e) => setPassword(e.target.value)}
              />
            </label>
            <p className="text-slate-500">{t.ownerHint}</p>
            {step === 'running' && <p className="text-slate-600">{t.running}</p>}
            {error && (
              <p role="alert" className="text-red-600">
                {error}
              </p>
            )}
          </>
        )}
      </div>
    </Modal>
  );
}
