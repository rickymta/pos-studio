import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { WriteLockNote } from '@/components/ConnectionBanner';
import { BottomSheet } from '@/components/mobile/BottomSheet';
import { MoneyInput } from '@/components/NumberInputs';
import { inputCls } from '@/components/styles';
import type { SupplierPage } from '@/features/catalog/productModel';
import { missingExpiry } from '@/features/purchasing/purchaseModel';
import type { PayMethod, Purchase } from '@/features/purchasing/purchaseModel';
import { useWriteLock } from '@/hooks/useWriteLock';
import { reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateInventory } from '@/lib/api/invalidate';
import { formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';

const t = vi.mobile.purchase;
const errs = vi.purchasing.form.errors;
const label = 'mb-1 block text-slate-600';

export interface CompleteSheetProps {
  order: Purchase;
  onClose: () => void;
  /** Phiếu đã hoàn thành. */
  onDone: (order: Purchase) => void;
}

function Row({ k, v, strong }: { k: string; v: number; strong?: boolean }) {
  return (
    <p className={`flex justify-between ${strong ? 'text-base font-semibold' : ''}`}>
      <span className={strong ? '' : 'text-slate-600'}>{k}</span>
      <span>{formatVnd(v)}</span>
    </p>
  );
}

/**
 * Hoàn thành phiếu nhập trên điện thoại (A15, chỉ khi có `purchase.complete`): chọn NCC (bắt buộc
 * khi còn nợ, K2), xem tổng, "Đã trả" + phương thức. Dòng hàng theo lô thiếu HSD chặn hoàn thành.
 * Xác nhận → `PATCH` đầu phiếu → `POST complete`. Chiết khấu cả phiếu chỉ sửa trên máy tính.
 */
export function CompleteSheet({ order, onClose, onDone }: CompleteSheetProps) {
  const api = useApi();
  const qc = useQueryClient();
  const locked = useWriteLock();
  const [supplierId, setSupplierId] = useState(order.supplier_id ?? '');
  const [paid, setPaid] = useState(order.paid ?? 0);
  const [method, setMethod] = useState<PayMethod>(order.paid_method);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const suppliers = useQuery({
    queryKey: ['suppliers', { picker: true }],
    queryFn: () => api.get<SupplierPage>('/api/v1/suppliers', { limit: 200 }),
    retry: false,
  });
  const items = suppliers.data?.items ?? [];
  const options =
    order.supplier_id && !items.some((s) => s.id === order.supplier_id)
      ? [{ id: order.supplier_id, name: order.supplier_name ?? order.supplier_id }, ...items]
      : items;

  const subtotal = order.subtotal ?? 0;
  const discount = order.discount ?? 0;
  const total = subtotal - discount;
  const debt = total - paid;
  const missing = order.lines.filter(missingExpiry);

  let blocked: string | null = null;
  if (order.lines.length === 0) blocked = errs.noLines;
  else if (missing.length > 0) blocked = errs.missingExpiry;
  else if (paid > total) blocked = errs.paidTooLarge;
  else if (debt > 0 && !supplierId) blocked = errs.needSupplier;

  async function complete() {
    if (blocked || busy || locked) return;
    setBusy(true);
    setError(null);
    const base = `/api/v1/purchases/${order.id}`;
    try {
      const patched = await api.patch<Purchase>(base, {
        supplier_id: supplierId || null,
        paid,
        paid_method: method,
      });
      qc.setQueryData(['purchase', order.id], patched);
      const done = await api.post<Purchase>(`${base}/complete`);
      qc.setQueryData(['purchase', order.id], done);
      invalidateInventory(qc);
      toast.success(vi.purchasing.form.completed);
      onDone(done);
    } catch (e) {
      setError(reasonMessage(e));
      void qc.invalidateQueries({ queryKey: ['purchase', order.id] });
    } finally {
      setBusy(false);
    }
  }

  return (
    <BottomSheet
      open
      onClose={onClose}
      title={t.completeTitle(order.code)}
      footer={
        <button
          type="button"
          onClick={() => void complete()}
          disabled={blocked !== null || busy || locked}
          className="min-h-12 w-full rounded-lg bg-blue-600 text-base font-medium text-white disabled:opacity-50"
        >
          {busy ? t.completing : t.complete}
        </button>
      }
    >
      <div className="space-y-4">
        <p className="text-slate-500">{t.completeHint}</p>
        <label className="block">
          <span className={label}>{t.supplier}</span>
          <select
            aria-label={t.supplier}
            value={supplierId}
            onChange={(e) => setSupplierId(e.target.value)}
            className={`${inputCls} min-h-11 rounded-lg text-base`}
          >
            <option value="">{vi.purchasing.form.noSupplier}</option>
            {options.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
        </label>

        <div className="space-y-1">
          <Row k={t.subtotal} v={subtotal} />
          {discount > 0 && <Row k={t.discount} v={discount} />}
          <Row k={t.payable} v={total} strong />
          <p className="text-xs text-slate-500">{t.discountNote}</p>
        </div>

        <div className="grid grid-cols-[1fr_auto] items-end gap-2">
          <label className="block">
            <span className={label}>{t.paid}</span>
            <MoneyInput
              aria-label={t.paid}
              value={paid}
              invalid={paid > total}
              onChange={setPaid}
              className="min-h-11 rounded-lg text-base"
            />
          </label>
          <button
            type="button"
            onClick={() => setPaid(total)}
            className="min-h-11 rounded-lg border border-slate-300 bg-white px-3"
          >
            {t.payFull}
          </button>
        </div>
        <fieldset>
          <legend className={label}>{t.method}</legend>
          <div className="flex gap-2">
            {(['cash', 'transfer'] as const).map((m) => (
              <button
                key={m}
                type="button"
                aria-pressed={method === m}
                onClick={() => setMethod(m)}
                className={`min-h-11 flex-1 rounded-lg border px-3 ${
                  method === m
                    ? 'border-blue-600 bg-blue-50 font-semibold text-blue-700'
                    : 'border-slate-300 bg-white'
                }`}
              >
                {vi.purchasing.payMethod[m]}
              </button>
            ))}
          </div>
        </fieldset>
        <Row k={t.debt} v={Math.max(0, debt)} />

        {missing.length > 0 && (
          <div role="alert" className="rounded-lg bg-red-50 p-3 text-red-700">
            <p className="font-medium">{t.missingExpiry}</p>
            <ul className="mt-1 list-disc pl-5">
              {missing.map((l) => (
                <li key={l.id}>{l.product_name}</li>
              ))}
            </ul>
          </div>
        )}
        {blocked && missing.length === 0 && <p className="text-amber-700">{blocked}</p>}
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
        <WriteLockNote />
      </div>
    </BottomSheet>
  );
}
