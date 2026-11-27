import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { MoneyInput } from '@/components/NumberInputs';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, definitelyNotSaved, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import type { components } from '@/lib/api/schema';
import { toast } from '@/lib/toast';
import { uuid7 } from '@/lib/uuid7';
import { vi } from '@/locales/vi';
import { useCurrentShift } from './cashModel';
import type { CashEntry, CashSource, PayMethod } from './cashModel';

type ManualCashEntry = components['schemas']['ManualCashEntryRequest'];

const t = vi.cash.entryDialog;

/**
 * Phiếu thu / chi lập tay (`cash.entry`). Nguồn: két ca đang mở của quầy này (chỉ khi quầy có ca
 * mở) hoặc quỹ cửa hàng. Phiếu tay không huỷ được (S15).
 *
 * Idempotent: `id` sinh lúc mở hộp. Lỗi mạng / 5xx thì khoá các ô, "Thử lại" gửi lại đúng phiếu đã
 * gửi (máy chính không ghi trùng).
 */
export function CashEntryDialog({
  kind,
  onClose,
}: {
  kind: 'receipt' | 'payment';
  onClose: () => void;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const shift = useCurrentShift();
  const hasShift = Boolean(shift.data);
  const [amount, setAmount] = useState(0);
  const [method, setMethod] = useState<PayMethod>('cash');
  const [picked, setPicked] = useState<CashSource | null>(null);
  const [note, setNote] = useState('');
  const [errors, setErrors] = useState<Partial<Record<string, string>>>({});
  const [saving, setSaving] = useState(false);
  const [clientId] = useState(uuid7);
  /** Phiếu đã gửi mà chưa rõ kết quả: khoá ô, "Thử lại" gửi lại đúng phiếu này. */
  const [pending, setPending] = useState<ManualCashEntry | null>(null);
  const source: CashSource = picked ?? (hasShift ? 'shift' : 'store_fund');
  const locked = pending !== null;
  const writeLocked = useWriteLock();

  async function send(body: ManualCashEntry) {
    setSaving(true);
    setErrors({});
    try {
      const e = await api.post<CashEntry>('/api/v1/cash-entries', body);
      invalidateSales(qc);
      toast.success(e.replayed ? t.replayed(e.code) : t.created(e.code));
      onClose();
    } catch (e) {
      if (definitelyNotSaved(e, pending !== null)) {
        setPending(null);
        const field =
          e instanceof ApiError && e.code === 'VALIDATION_FAILED'
            ? (e.details as { field?: string } | undefined)?.field
            : undefined;
        const known = field === 'amount' || field === 'note' || field === 'source';
        setErrors({ [known ? field : 'form']: reasonMessage(e) });
      } else {
        setPending(body);
        // 401/403 lúc "Thử lại": báo lý do (đăng nhập lại / đổi người) nhưng vẫn giữ khoá.
        const why = e instanceof ApiError && e.status >= 400 ? `${reasonMessage(e)} ` : '';
        setErrors({ form: why + t.unknown });
      }
      setSaving(false);
    }
  }

  function save() {
    if (pending) return void send(pending);
    const errs: Record<string, string> = {};
    if (amount <= 0) errs.amount = t.amountError;
    if (note.trim() === '') errs.note = t.noteError;
    setErrors(errs);
    if (Object.keys(errs).length > 0) return;
    void send({ id: clientId, kind, method, amount, source, note: note.trim() });
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={kind === 'receipt' ? t.receiptTitle : t.paymentTitle}
      footer={
        <>
          <button type="button" onClick={onClose} className={btnSecondary}>
            {vi.common.cancel}
          </button>
          <button
            type="button"
            onClick={save}
            disabled={saving || writeLocked}
            className={btnPrimary}
          >
            {locked ? vi.common.retry : t.submit}
          </button>
        </>
      }
    >
      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <div className="grid grid-cols-2 gap-3">
          <Field label={t.amount} error={errors.amount}>
            <MoneyInput
              autoFocus
              aria-label={t.amount}
              value={amount}
              invalid={Boolean(errors.amount)}
              onChange={setAmount}
              disabled={locked}
            />
          </Field>
          <Field label={t.method}>
            <select
              value={method}
              onChange={(e) => setMethod(e.target.value as PayMethod)}
              disabled={locked}
              className={inputCls}
            >
              {(['cash', 'transfer'] as const).map((m) => (
                <option key={m} value={m}>
                  {vi.purchasing.payMethod[m]}
                </option>
              ))}
            </select>
          </Field>
        </div>
        <Field label={t.source} error={errors.source}>
          <select
            value={source}
            onChange={(e) => setPicked(e.target.value as CashSource)}
            disabled={locked}
            className={inputCls}
          >
            {hasShift && <option value="shift">{t.sourceShift}</option>}
            <option value="store_fund">{t.sourceStoreFund}</option>
          </select>
        </Field>
        <Field label={t.note} error={errors.note} hint={t.noteHint}>
          <input
            value={note}
            maxLength={500}
            onChange={(e) => setNote(e.target.value)}
            disabled={locked}
            className={`${inputCls} ${errors.note ? inputErrCls : ''}`}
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
