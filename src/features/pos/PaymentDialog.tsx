import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { Modal } from '@/components/Modal';
import { WriteLockNote } from '@/components/ConnectionBanner';
import { MoneyInput } from '@/components/NumberInputs';
import { btnPrimary, btnSecondary } from '@/components/styles';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { useWriteLock } from '@/hooks/useWriteLock';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { changeSuggestions, settle } from './posModel';
import type { PosTab } from './posModel';

type SalesSettings = components['schemas']['SalesSettingsDto'];
type VietQr = components['schemas']['VietQrDto'];
type VietQrRequest = components['schemas']['VietQrRequest'];

const t = vi.pos.pay;

export interface Payment {
  paid_cash: number;
  paid_transfer: number;
}

interface PaymentDialogProps {
  tab: PosTab;
  total: number;
  /** Có quyền `sale.customer_debt`. */
  canDebt: boolean;
  busy: boolean;
  onConfirm: (p: Payment) => void;
  onClose: () => void;
}

/**
 * Thanh toán (F9): tiền mặt điền sẵn bằng tổng, gợi ý tiền khách đưa, chuyển khoản (VietQR nếu
 * đã cài: thu ngân tự xác nhận "Đã nhận"), phần thiếu ghi nợ khách. Enter để xác nhận.
 */
export function PaymentDialog({
  tab,
  total,
  canDebt,
  busy,
  onConfirm,
  onClose,
}: PaymentDialogProps) {
  const api = useApi();
  const [cash, setCash] = useState(total);
  const [transfer, setTransferRaw] = useState(0);
  const [received, setReceived] = useState(false);
  const { change, debt } = settle(total, cash, transfer);

  const settings = useQuery({
    queryKey: ['sales-settings'],
    queryFn: () => api.get<SalesSettings>('/api/v1/settings/sales'),
    staleTime: 60_000,
  });
  const vietqr = settings.data?.vietqr ?? null;
  const qrAmount = useDebouncedValue(transfer, 300);
  const qrWanted = vietqr !== null && transfer > 0 && transfer <= total;
  const qr = useQuery({
    queryKey: ['vietqr', tab.id, qrAmount],
    queryFn: () =>
      api.post<VietQr>('/api/v1/sales/vietqr', {
        invoice_id: tab.id,
        amount: qrAmount,
      } satisfies VietQrRequest),
    enabled: qrWanted && qrAmount === transfer,
    staleTime: Infinity,
    retry: false,
  });

  function setTransfer(n: number) {
    setTransferRaw(n);
    setReceived(false);
  }

  const reason =
    transfer > total
      ? t.transferOverTotal
      : debt > 0 && !tab.customer
        ? t.debtNeedsCustomer
        : debt > 0 && !canDebt
          ? t.debtNoPermission
          : qrWanted && !received
            ? t.confirmTransfer
            : null;
  // Mất kết nối: không gửi (Enter cũng không), để tab không rơi vào "chưa rõ kết quả".
  const writeLocked = useWriteLock();
  const canConfirm = reason === null && !busy && !writeLocked;

  function confirm() {
    if (!canConfirm) return;
    onConfirm({ paid_cash: cash, paid_transfer: transfer });
  }

  return (
    <Modal
      open
      onClose={() => !busy && onClose()}
      title={t.title}
      widthClass="w-[34rem]"
      onKeyDown={(e) => {
        if (e.key === 'Enter' && !(e.target instanceof HTMLButtonElement)) {
          e.preventDefault();
          confirm();
        }
      }}
      footer={
        <>
          <button type="button" className={btnSecondary} disabled={busy} onClick={onClose}>
            {vi.common.cancel}
          </button>
          <button
            type="button"
            className={`${btnPrimary} px-6`}
            disabled={!canConfirm}
            onClick={confirm}
          >
            {busy ? t.sending : t.confirm}
          </button>
        </>
      }
    >
      <div className="space-y-4">
        <WriteLockNote />
        <div className="flex items-baseline justify-between">
          <span className="text-slate-600">{t.total}</span>
          <span className="text-2xl font-semibold text-blue-700 tabular-nums">
            {formatVnd(total)}
          </span>
        </div>

        <label className="block space-y-1">
          <span>{t.cash}</span>
          <MoneyInput
            autoFocus
            aria-label={t.cash}
            value={cash}
            onChange={setCash}
            className="text-lg"
          />
        </label>
        <div className="flex flex-wrap gap-2" aria-label={t.suggestions}>
          {changeSuggestions(Math.max(0, total - transfer)).map((v) => (
            <button
              key={v}
              type="button"
              onClick={() => setCash(v)}
              className={`${btnSecondary} tabular-nums ${v === cash ? 'border-blue-500 bg-blue-50' : ''}`}
            >
              {formatVnd(v)}
            </button>
          ))}
        </div>

        <label className="block space-y-1">
          <span>{t.transfer}</span>
          <div className="flex gap-2">
            <MoneyInput
              aria-label={t.transfer}
              value={transfer}
              invalid={transfer > total}
              onChange={setTransfer}
            />
            <button
              type="button"
              className={`${btnSecondary} shrink-0`}
              onClick={() => {
                setTransfer(total);
                setCash(0);
              }}
            >
              {t.allTransfer}
            </button>
          </div>
        </label>

        {qrWanted && (
          <div className="flex gap-4 rounded border border-slate-200 p-3">
            {qr.data && qr.data.amount === transfer ? (
              <img
                alt={t.qrAlt}
                className="h-40 w-40 shrink-0"
                src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(qr.data.svg)}`}
              />
            ) : (
              <div className="flex h-40 w-40 shrink-0 items-center justify-center bg-slate-50 text-slate-400">
                {qr.isError ? '' : t.qrLoading}
              </div>
            )}
            <div className="min-w-0 space-y-1">
              {qr.isError && (
                <p role="alert" className="text-red-600">
                  {errorMessage(qr.error)}
                </p>
              )}
              {qr.data && (
                <>
                  <div className="text-slate-600">{t.qrContent}</div>
                  <div className="font-mono text-lg font-semibold">{qr.data.code}</div>
                  <div className="text-slate-600">
                    {qr.data.account_name} · {qr.data.account_no}
                  </div>
                </>
              )}
              <label className="flex items-center gap-2 pt-2 font-medium">
                <input
                  type="checkbox"
                  checked={received}
                  onChange={(e) => setReceived(e.target.checked)}
                />
                {t.received}
              </label>
            </div>
          </div>
        )}

        <dl className="grid grid-cols-2 gap-1 border-t border-slate-200 pt-3 text-base">
          <dt>{t.change}</dt>
          <dd className="text-right font-semibold tabular-nums">{formatVnd(change)}</dd>
          {debt > 0 && (
            <>
              <dt className="text-amber-700">{t.debt}</dt>
              <dd className="text-right font-semibold text-amber-700 tabular-nums">
                {formatVnd(debt)}
              </dd>
            </>
          )}
        </dl>
        {tab.customer && <p className="text-slate-600">{t.customer(tab.customer.name)}</p>}
        {reason && (
          <p role="alert" className="text-red-600">
            {reason}
          </p>
        )}
      </div>
    </Modal>
  );
}
