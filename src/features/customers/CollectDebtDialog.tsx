import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { MoneyInput } from '@/components/NumberInputs';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import type { components } from '@/lib/api/schema';
import { formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

type Customer = components['schemas']['CustomerDto'];
type CashEntry = components['schemas']['CashEntryDto'];
type Shift = components['schemas']['ShiftDto'];
type PayMethod = components['schemas']['PayMethodDto'];
type CashSource = components['schemas']['CashSourceDto'];
type CustomerPayment = components['schemas']['CustomerPaymentRequest'];

const t = vi.customers;

/**
 * Thu nợ khách (`partner.debt`): tiền vào két ca đang mở của quầy này (chỉ khi quầy có ca mở)
 * hoặc quỹ cửa hàng. Được thu vượt nợ.
 */
export function CollectDebtDialog({
  customer,
  onClose,
}: {
  customer: Customer;
  onClose: () => void;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const canShift = useSession((s) => s.can('cash.shift'));
  const shift = useQuery({
    queryKey: ['shift-current'],
    queryFn: () => api.get<Shift | null>('/api/v1/shifts/current'),
    enabled: canShift,
  });
  const hasShift = Boolean(shift.data);
  const [amount, setAmount] = useState(Math.max(customer.debt_balance, 0));
  const [method, setMethod] = useState<PayMethod>('cash');
  const [picked, setPicked] = useState<CashSource | null>(null);
  const [note, setNote] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  // Mặc định vào két ca nếu quầy đang mở ca.
  const source: CashSource = picked ?? (hasShift ? 'shift' : 'store_fund');

  async function collect() {
    if (amount <= 0) {
      setError(t.amountError);
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const body: CustomerPayment = { amount, method, source, note: note.trim() || null };
      const entry = await api.post<CashEntry>(`/api/v1/customers/${customer.id}/payments`, body);
      invalidateSales(qc);
      toast.success(t.collected(entry.code));
      onClose();
    } catch (e) {
      setError(reasonMessage(e));
      setSaving(false);
    }
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={t.collectTitle(customer.name)}
      footer={
        <>
          <button type="button" onClick={onClose} className={btnSecondary}>
            {vi.common.cancel}
          </button>
          <button
            type="button"
            onClick={() => void collect()}
            disabled={saving}
            className={btnPrimary}
          >
            {t.collect}
          </button>
        </>
      }
    >
      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          void collect();
        }}
      >
        <p>
          {`${t.currentDebt}: `}
          <span className="font-semibold">{formatVnd(customer.debt_balance)}</span>
        </p>
        <div className="grid grid-cols-2 gap-3">
          <Field label={t.amount}>
            <MoneyInput
              autoFocus
              value={amount}
              invalid={error === t.amountError}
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
        <Field label={t.source}>
          <select
            value={source}
            onChange={(e) => setPicked(e.target.value as CashSource)}
            className={inputCls}
          >
            {hasShift && <option value="shift">{t.sourceShift}</option>}
            <option value="store_fund">{t.sourceStoreFund}</option>
          </select>
        </Field>
        <Field label={t.note}>
          <input
            value={note}
            maxLength={500}
            onChange={(e) => setNote(e.target.value)}
            className={inputCls}
          />
        </Field>
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}
