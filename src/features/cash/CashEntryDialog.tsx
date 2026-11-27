import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { MoneyInput } from '@/components/NumberInputs';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { ApiError, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import type { components } from '@/lib/api/schema';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useCurrentShift } from './cashModel';
import type { CashEntry, CashSource, PayMethod } from './cashModel';

type ManualCashEntry = components['schemas']['ManualCashEntryRequest'];

const t = vi.cash.entryDialog;

/**
 * Phiếu thu / chi lập tay (`cash.entry`). Nguồn: két ca đang mở của quầy này (chỉ khi quầy có ca
 * mở) hoặc quỹ cửa hàng. Phiếu tay không huỷ được (S15).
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
  const source: CashSource = picked ?? (hasShift ? 'shift' : 'store_fund');

  async function save() {
    const errs: Record<string, string> = {};
    if (amount <= 0) errs.amount = t.amountError;
    if (note.trim() === '') errs.note = t.noteError;
    setErrors(errs);
    if (Object.keys(errs).length > 0) return;
    setSaving(true);
    try {
      const body: ManualCashEntry = { kind, method, amount, source, note: note.trim() };
      const e = await api.post<CashEntry>('/api/v1/cash-entries', body);
      invalidateSales(qc);
      toast.success(t.created(e.code));
      onClose();
    } catch (e) {
      const field =
        e instanceof ApiError && e.code === 'VALIDATION_FAILED'
          ? (e.details as { field?: string } | undefined)?.field
          : undefined;
      const known = field === 'amount' || field === 'note' || field === 'source';
      setErrors({ [known ? field : 'form']: reasonMessage(e) });
      setSaving(false);
    }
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
            onClick={() => void save()}
            disabled={saving}
            className={btnPrimary}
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
          void save();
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
            />
          </Field>
          <Field label={t.method}>
            <select
              value={method}
              onChange={(e) => setMethod(e.target.value as PayMethod)}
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
