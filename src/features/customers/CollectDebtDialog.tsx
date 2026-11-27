import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { MoneyInput } from '@/components/NumberInputs';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, definitelyNotSaved, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import type { components } from '@/lib/api/schema';
import { formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { uuid7 } from '@/lib/uuid7';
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
 *
 * Idempotent: `id` sinh lúc mở hộp. Lỗi mạng / 5xx thì khoá các ô, "Thử lại" gửi lại đúng phiếu đã
 * gửi (máy chính không trừ nợ hai lần).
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
  const [clientId] = useState(uuid7);
  /** Phiếu đã gửi mà chưa rõ kết quả: khoá ô, "Thử lại" gửi lại đúng phiếu này. */
  const [pending, setPending] = useState<CustomerPayment | null>(null);
  const locked = pending !== null;
  const writeLocked = useWriteLock();
  // Mặc định vào két ca nếu quầy đang mở ca.
  const source: CashSource = picked ?? (hasShift ? 'shift' : 'store_fund');

  async function send(body: CustomerPayment) {
    setSaving(true);
    setError(null);
    try {
      const entry = await api.post<CashEntry>(`/api/v1/customers/${customer.id}/payments`, body);
      invalidateSales(qc);
      toast.success(entry.replayed ? t.collectReplayed(entry.code) : t.collected(entry.code));
      onClose();
    } catch (e) {
      if (definitelyNotSaved(e, pending !== null)) {
        setPending(null);
        setError(reasonMessage(e));
      } else {
        setPending(body);
        // 401/403 lúc "Thử lại": báo lý do (đăng nhập lại / đổi người) nhưng vẫn giữ khoá.
        const why = e instanceof ApiError && e.status >= 400 ? `${reasonMessage(e)} ` : '';
        setError(why + t.collectUnknown);
      }
      setSaving(false);
    }
  }

  function collect() {
    if (pending) return void send(pending);
    if (amount <= 0) {
      setError(t.amountError);
      return;
    }
    void send({ id: clientId, amount, method, source, note: note.trim() || null });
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
            onClick={collect}
            disabled={saving || writeLocked}
            className={btnPrimary}
          >
            {locked ? vi.common.retry : t.collect}
          </button>
        </>
      }
    >
      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          collect();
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
        <Field label={t.source}>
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
        <Field label={t.note}>
          <input
            value={note}
            maxLength={500}
            onChange={(e) => setNote(e.target.value)}
            disabled={locked}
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
