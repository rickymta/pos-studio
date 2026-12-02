import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { WriteLockNote } from '@/components/ConnectionBanner';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { MoneyInput } from '@/components/NumberInputs';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import type { components } from '@/lib/api/schema';
import { formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { diffView } from './cashModel';
import type { Shift } from './cashModel';
import { ShiftPrintActions } from './ShiftPrintActions';

type CloseShiftRequest = components['schemas']['CloseShiftRequest'];

const t = vi.cash.closeDialog;

/**
 * Chốt ca: gõ tiền đếm được thì chênh lệch so với tiền phải có hiện ngay (đỏ thiếu, xanh thừa);
 * số tiền nộp về quỹ cửa hàng từ 0 tới tiền đếm được. Máy chính tính lại tiền phải có lúc chốt.
 * Chốt xong hộp vẫn mở với các nút in phiếu chốt ca (nhiệt / A4 / xem trước) tới khi bấm Đóng.
 */
export function CloseShiftDialog({
  shift,
  onClose,
  onClosed,
}: {
  shift: Shift;
  onClose: () => void;
  onClosed?: (s: Shift) => void;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const expected = shift.totals.expected_cash;
  // Không điền sẵn tiền phải có: thu ngân phải đếm thật.
  const [counted, setCounted] = useState(0);
  const [handed, setHanded] = useState(0);
  const [note, setNote] = useState('');
  const [errors, setErrors] = useState<Partial<Record<string, string>>>({});
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<Shift | null>(null);
  const writeLocked = useWriteLock();
  const diff = diffView(counted - expected);

  async function submit() {
    if (busy || writeLocked) return;
    if (handed > counted) {
      setErrors({ handed_to_store_fund: t.handedTooMuch });
      return;
    }
    setErrors({});
    setBusy(true);
    try {
      const body: CloseShiftRequest = {
        counted_cash: counted,
        handed_to_store_fund: handed,
        note: note.trim() || null,
      };
      const s = await api.post<Shift>(`/api/v1/shifts/${encodeURIComponent(shift.id)}/close`, body);
      invalidateSales(qc);
      toast.success(t.closed(diffView(s.diff ?? 0).text));
      onClosed?.(s);
      // Giữ hộp mở để in phiếu chốt ca (nhiệt / A4).
      setDone(s);
      setBusy(false);
    } catch (e) {
      const field =
        e instanceof ApiError && e.code === 'VALIDATION_FAILED'
          ? (e.details as { field?: string } | undefined)?.field
          : undefined;
      setErrors({
        [field === 'counted_cash' || field === 'handed_to_store_fund' ? field : 'form']:
          reasonMessage(e),
      });
      setBusy(false);
    }
  }

  if (done) {
    const d = diffView(done.diff ?? 0);
    return (
      <Modal
        open
        onClose={onClose}
        title={t.doneTitle}
        widthClass="w-[34rem]"
        footer={
          <>
            <ShiftPrintActions shiftId={done.id} primary thermalLabel={vi.cash.print.thermal} />
            <button type="button" className={btnSecondary} onClick={onClose}>
              {t.close}
            </button>
          </>
        }
      >
        <div className="space-y-3">
          <p>{t.done}</p>
          <p className="flex justify-between">
            <span className="text-slate-600">{t.diff}</span>
            <span data-testid="closed-diff" className={`font-semibold ${d.cls}`}>
              {d.text}
            </span>
          </p>
          <p className="flex justify-between">
            <span className="text-slate-600">{t.handed}</span>
            <span className="font-semibold">{formatVnd(done.handed_to_store_fund)}</span>
          </p>
        </div>
      </Modal>
    );
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={t.title}
      widthClass="w-[28rem]"
      footer={
        <>
          <button type="button" className={btnSecondary} onClick={onClose}>
            {vi.common.cancel}
          </button>
          <button
            type="button"
            className={btnPrimary}
            disabled={busy || writeLocked}
            onClick={() => void submit()}
          >
            {t.submit}
          </button>
        </>
      }
    >
      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <WriteLockNote />
        <p className="flex justify-between">
          <span className="text-slate-600">{t.expected}</span>
          <span data-testid="expected-cash" className="font-semibold">
            {formatVnd(expected)}
          </span>
        </p>
        <Field label={t.counted} error={errors.counted_cash}>
          <MoneyInput
            autoFocus
            aria-label={t.counted}
            value={counted}
            invalid={Boolean(errors.counted_cash)}
            onChange={setCounted}
          />
        </Field>
        <p className="flex justify-between">
          <span className="text-slate-600">{t.diff}</span>
          <span data-testid="cash-diff" className={`font-semibold ${diff.cls}`}>
            {diff.text}
          </span>
        </p>
        <Field label={t.handed} error={errors.handed_to_store_fund} hint={t.handedHint}>
          <div className="flex gap-2">
            <MoneyInput
              aria-label={t.handed}
              value={handed}
              invalid={Boolean(errors.handed_to_store_fund)}
              onChange={setHanded}
            />
            <button
              type="button"
              className={`${btnSecondary} shrink-0`}
              onClick={() => setHanded(counted)}
            >
              {t.handAll}
            </button>
          </div>
        </Field>
        <Field label={t.note}>
          <input
            value={note}
            maxLength={500}
            onChange={(e) => setNote(e.target.value)}
            className={inputCls}
          />
        </Field>
        {errors.form && (
          <p role="alert" className="text-red-600">
            {errors.form}
          </p>
        )}
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}
