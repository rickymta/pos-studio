import { useState } from 'react';
import { Modal } from '@/components/Modal';
import { WriteLockNote } from '@/components/ConnectionBanner';
import { MoneyInput } from '@/components/NumberInputs';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { useWriteLock } from '@/hooks/useWriteLock';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';

type Shift = components['schemas']['ShiftDto'];
type OpenShiftRequest = components['schemas']['OpenShiftRequest'];

const t = vi.pos.openShift;

interface OpenShiftDialogProps {
  onOpened: (s: Shift) => void;
  /** Quay về màn quản lý (không mở ca thì không bán được). */
  onLeave: () => void;
}

/** Quầy chưa có ca: nhập tiền đầu ca rồi mở ca (`POST /shifts`). Enter để mở. */
export function OpenShiftDialog({ onOpened, onLeave }: OpenShiftDialogProps) {
  const api = useApi();
  const [cash, setCash] = useState(0);
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const writeLocked = useWriteLock();

  async function open() {
    if (busy || writeLocked) return;
    setBusy(true);
    setError(null);
    try {
      const body: OpenShiftRequest = { opening_cash: cash, note: note.trim() || null };
      onOpened(await api.post<Shift>('/api/v1/shifts', body));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      open
      onClose={() => {}}
      title={t.title}
      widthClass="w-[26rem]"
      onKeyDown={(e) => {
        if (e.key === 'Enter' && !(e.target instanceof HTMLButtonElement)) {
          e.preventDefault();
          void open();
        }
      }}
      footer={
        <>
          <button type="button" className={btnSecondary} onClick={onLeave}>
            {t.leave}
          </button>
          <button
            type="button"
            className={btnPrimary}
            disabled={busy || writeLocked}
            onClick={() => void open()}
          >
            {t.submit}
          </button>
        </>
      }
    >
      <p className="mb-3 text-slate-600">{t.body}</p>
      <WriteLockNote />
      <label className="block space-y-1">
        <span>{t.openingCash}</span>
        <MoneyInput autoFocus aria-label={t.openingCash} value={cash} onChange={setCash} />
      </label>
      <label className="mt-3 block space-y-1">
        <span>{t.note}</span>
        <input
          aria-label={t.note}
          value={note}
          maxLength={500}
          onChange={(e) => setNote(e.target.value)}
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
