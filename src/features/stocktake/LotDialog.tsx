import { useQuery } from '@tanstack/react-query';
import { useId, useState } from 'react';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import type { Product } from '@/features/catalog/productModel';
import { formatDay } from '@/features/purchasing/purchaseModel';
import type { LotStock } from '@/features/purchasing/purchaseModel';
import { useApi } from '@/lib/api/hooks';
import { formatQty } from '@/lib/format';
import { vi } from '@/locales/vi';

const t = vi.stocktake.form.lotDialog;

export type LotChoice =
  { kind: 'existing'; lotId: string } | { kind: 'new'; lotNo: string; expiry: string };

const NEW = '__new__';

/** Hỏi lô khi đếm hàng theo lô: chọn lô đang có tồn hoặc nhập hạn dùng của lô mới tìm thấy. */
export function LotDialog({
  product,
  initial,
  showQty,
  onConfirm,
  onClose,
}: {
  product: Product;
  /** Lô vừa đếm của hàng này, chọn sẵn. */
  initial?: LotChoice;
  /**
   * Hiện tồn hệ thống của từng lô. Chỉ bật khi có `stocktake.balance`: người chỉ có
   * `stocktake.count` đếm mù (M2), kể cả trong hộp chọn lô.
   */
  showQty: boolean;
  onConfirm: (c: LotChoice) => void;
  onClose: () => void;
}) {
  const api = useApi();
  const formId = useId();
  const lotsQ = useQuery({
    queryKey: ['stock-lots', product.id],
    queryFn: () => api.get<LotStock[]>(`/api/v1/stock/${product.id}/lots`),
    retry: false,
  });
  const lots = (lotsQ.data ?? []).filter((l) => l.lot_id);
  const [picked, setPicked] = useState<string | null>(null);
  const [lotNo, setLotNo] = useState(initial?.kind === 'new' ? initial.lotNo : '');
  const [expiry, setExpiry] = useState(initial?.kind === 'new' ? initial.expiry : '');
  const [error, setError] = useState<string | null>(null);

  function fallback(): string {
    if (initial?.kind === 'new') return NEW;
    if (initial?.kind === 'existing' && lots.some((l) => l.lot_id === initial.lotId))
      return initial.lotId;
    return lots.length === 1 ? (lots[0]!.lot_id ?? '') : '';
  }
  const choice = picked ?? fallback();

  function submit() {
    if (choice === NEW) {
      if (!/^\d{4}-\d{2}-\d{2}$/.test(expiry)) {
        setError(t.pickError);
        return;
      }
      onConfirm({ kind: 'new', lotNo, expiry });
    } else if (choice) onConfirm({ kind: 'existing', lotId: choice });
    else setError(t.pickError);
  }

  // Màn hẹp (< 640 px, điện thoại): dòng chọn lô và ô nhập cao ≥ 44 px cho cảm ứng; desktop như cũ.
  const radioCls =
    'flex min-h-11 cursor-pointer items-center gap-2 rounded px-2 py-1.5 hover:bg-slate-50 sm:min-h-0';
  const touchInput = `${inputCls} min-h-11 sm:min-h-0`;
  return (
    <Modal
      open
      onClose={onClose}
      title={t.title(product.name)}
      footer={
        <>
          <button type="button" onClick={onClose} className={btnSecondary}>
            {vi.common.cancel}
          </button>
          <button type="submit" form={formId} className={btnPrimary}>
            {t.confirm}
          </button>
        </>
      }
    >
      <form
        id={formId}
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <fieldset className="space-y-1">
          <legend className="mb-1 text-slate-600">{t.existing}</legend>
          {lotsQ.isPending && <p className="text-slate-500">{vi.catalog.common.loading}</p>}
          {!lotsQ.isPending && lots.length === 0 && <p className="text-slate-500">{t.noLots}</p>}
          {lots.map((l) => (
            <label key={l.lot_id} className={radioCls}>
              <input
                type="radio"
                name="lot"
                checked={choice === l.lot_id}
                onChange={() => {
                  setPicked(l.lot_id ?? '');
                  setError(null);
                }}
              />
              <span>
                {t.option(
                  l.lot_no || vi.stocktake.form.noLotNo,
                  l.expiry_date ? formatDay(l.expiry_date) : '—',
                )}
              </span>
              {showQty && (
                <span data-lot-qty className="ml-auto text-slate-500">
                  {formatQty(l.qty_milli, product.base_unit)}
                </span>
              )}
            </label>
          ))}
          <label className={radioCls}>
            <input
              type="radio"
              name="lot"
              checked={choice === NEW}
              onChange={() => {
                setPicked(NEW);
                setError(null);
              }}
            />
            <span>{t.newLot}</span>
          </label>
        </fieldset>
        <div className="grid grid-cols-2 gap-3 pl-6">
          <Field label={t.lotNo}>
            <input
              value={lotNo}
              maxLength={50}
              onChange={(e) => {
                setLotNo(e.target.value);
                setPicked(NEW);
              }}
              className={touchInput}
            />
          </Field>
          <Field label={t.expiry}>
            <input
              type="date"
              value={expiry}
              onChange={(e) => {
                setExpiry(e.target.value);
                setPicked(NEW);
                setError(null);
              }}
              className={touchInput}
            />
          </Field>
        </div>
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
      </form>
    </Modal>
  );
}
