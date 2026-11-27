import { useState } from 'react';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { discountText, parseDiscount, tabSummary } from './posModel';
import type { Discount, PosTab } from './posModel';

const t = vi.pos.discountDialog;

interface DiscountDialogProps {
  tab: PosTab;
  cap: number;
  onApply: (d: Discount | undefined) => void;
  onClose: () => void;
}

/** Giảm giá cả đơn (F4): gõ `10%` hoặc số tiền; trần tính cả giảm giá dòng. Enter áp dụng. */
export function DiscountDialog({ tab, cap, onApply, onClose }: DiscountDialogProps) {
  const [text, setText] = useState(discountText(tab.discount));
  const parsed = parseDiscount(text);
  const candidate = parsed === 'invalid' ? undefined : (parsed ?? undefined);
  const s = tabSummary({ ...tab, discount: candidate }, cap);
  const error =
    parsed === 'invalid'
      ? t.invalid
      : s.discount > s.subtotal
        ? t.overSubtotal
        : !s.capOk
          ? vi.pos.discountCap(cap)
          : null;

  function apply() {
    if (error) return;
    onApply(candidate);
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={t.title}
      widthClass="w-[26rem]"
      onKeyDown={(e) => {
        if (e.key === 'Enter') {
          e.preventDefault();
          apply();
        }
      }}
      footer={
        <>
          <button type="button" className={btnSecondary} onClick={onClose}>
            {vi.common.cancel}
          </button>
          <button type="button" className={btnPrimary} disabled={error !== null} onClick={apply}>
            {t.apply}
          </button>
        </>
      }
    >
      <label className="block space-y-1">
        <span>{t.label}</span>
        <input
          autoFocus
          aria-label={t.label}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onFocus={(e) => e.currentTarget.select()}
          aria-invalid={error !== null}
          className={`${inputCls} text-right text-lg ${error ? inputErrCls : ''}`}
        />
      </label>
      <p className="mt-1 text-sm text-slate-500">{t.hint(cap)}</p>
      {error && (
        <p role="alert" className="mt-2 text-red-600">
          {error}
        </p>
      )}
      <dl className="mt-3 grid grid-cols-2 gap-1 text-slate-700">
        <dt>{vi.pos.totals.subtotal}</dt>
        <dd className="text-right tabular-nums">{formatVnd(s.subtotal)}</dd>
        <dt>{vi.pos.totals.discount}</dt>
        <dd className="text-right tabular-nums">{formatVnd(s.discount)}</dd>
        <dt className="font-semibold">{vi.pos.totals.total}</dt>
        <dd className="text-right font-semibold tabular-nums">{formatVnd(s.total)}</dd>
      </dl>
    </Modal>
  );
}
