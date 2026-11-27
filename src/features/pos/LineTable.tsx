import { Trash2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { MilliInput, MoneyInput } from '@/components/NumberInputs';
import { inputCls, inputErrCls } from '@/components/styles';
import { formatQty, formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { discountText, lineIssue, lineView, overStock, parseDiscount } from './posModel';
import type { CartLine } from './posModel';
import { usePosStore } from './posStore';

const t = vi.pos.line;

interface LineTableProps {
  lines: CartLine[];
  selected: string | null;
  onSelect: (key: string) => void;
  /** Mức giảm giá tối đa (%) của người bán. */
  cap: number;
  canEditPrice: boolean;
  canDiscount: boolean;
  /** Tab đang khoá (đang gửi / chưa rõ kết quả). */
  locked: boolean;
}

/** Ô giảm giá dòng: gõ `10%` hoặc `5.000`; lỗi nhập hiện ngay trên ô. */
function DiscountCell({
  line,
  disabled,
  issue,
}: {
  line: CartLine;
  disabled: boolean;
  issue: string | null;
}) {
  const [text, setText] = useState<string | null>(null);
  const parsed = text === null ? null : parseDiscount(text);
  const invalid = parsed === 'invalid';
  return (
    <input
      aria-label={t.discountOf(line.name)}
      title={t.discountHint}
      disabled={disabled}
      value={text ?? discountText(line.discount)}
      aria-invalid={invalid || issue !== null}
      onFocus={(e) => {
        setText(discountText(line.discount));
        e.currentTarget.select();
      }}
      onChange={(e) => {
        setText(e.target.value);
        const d = parseDiscount(e.target.value);
        if (d !== 'invalid')
          usePosStore.getState().updateLine(line.key, { discount: d ?? undefined });
      }}
      onBlur={() => setText(null)}
      className={`${inputCls} text-right ${invalid || issue ? inputErrCls : ''}`}
    />
  );
}

/** Bảng dòng hàng của hoá đơn đang mở. */
export function LineTable({
  lines,
  selected,
  onSelect,
  cap,
  canEditPrice,
  canDiscount,
  locked,
}: LineTableProps) {
  const store = usePosStore.getState;
  const selRef = useRef<HTMLTableRowElement>(null);
  useEffect(() => {
    selRef.current?.scrollIntoView?.({ block: 'nearest' });
  }, [selected]);

  if (lines.length === 0) {
    return <div className="p-10 text-center text-slate-400">{t.empty}</div>;
  }
  return (
    <table className="w-full border-collapse">
      <thead className="sticky top-0 z-10 bg-slate-100 text-left text-slate-600">
        <tr>
          <th className="w-10 px-2 py-2 text-center">#</th>
          {/* Màn hẹp: giữ tên hàng đủ rộng, bảng cuộn ngang thay vì bẻ mỗi chữ một dòng. */}
          <th className="min-w-[12rem] px-2 py-2">{t.name}</th>
          <th className="w-28 px-2 py-2">{t.unit}</th>
          <th className="w-24 px-2 py-2 text-right">{t.qty}</th>
          <th className="w-32 px-2 py-2 text-right">{t.price}</th>
          <th className="w-28 px-2 py-2 text-right">{t.discount}</th>
          <th className="w-32 px-2 py-2 text-right">{t.total}</th>
          <th className="w-10" />
        </tr>
      </thead>
      <tbody>
        {lines.map((l, i) => {
          const view = lineView(l);
          const issue = lineIssue(l, cap);
          const isSel = l.key === selected;
          const warn = overStock(l);
          return (
            <tr
              key={l.key}
              ref={isSel ? selRef : undefined}
              aria-selected={isSel}
              onClick={() => onSelect(l.key)}
              className={`border-b border-slate-200 align-top ${
                l.error ? 'bg-red-50' : isSel ? 'bg-blue-50' : 'bg-white'
              }`}
            >
              <td className="px-2 py-2 text-center text-slate-500">{i + 1}</td>
              <td className="px-2 py-2">
                <div className="font-medium">{l.name}</div>
                <div className="font-mono text-xs text-slate-500">
                  {l.sku}
                  {l.scale_code && <span className="ml-2">{t.scale(l.scale_code)}</span>}
                </div>
                {warn && !l.error && (
                  <div className="mt-0.5 text-xs text-amber-700">
                    {t.overStock(formatQty(l.sellable_milli, l.base_unit))}
                  </div>
                )}
                {l.error && (
                  <div role="alert" className="mt-0.5 text-xs font-medium text-red-700">
                    {l.error}
                  </div>
                )}
                {issue && (
                  <div role="alert" className="mt-0.5 text-xs text-red-700">
                    {issue}
                  </div>
                )}
              </td>
              <td className="px-2 py-1.5">
                <select
                  aria-label={t.unitOf(l.name)}
                  value={l.unit_id}
                  disabled={locked || Boolean(l.scale_code) || l.units.length <= 1}
                  onChange={(e) => store().setUnit(l.key, e.target.value)}
                  className={inputCls}
                >
                  {l.units.map((u) => (
                    <option key={u.unit_id} value={u.unit_id}>
                      {u.name}
                    </option>
                  ))}
                </select>
              </td>
              <td className="px-2 py-1.5">
                <MilliInput
                  aria-label={t.qtyOf(l.name)}
                  value={l.qty_milli}
                  disabled={locked || Boolean(l.scale_code)}
                  invalid={l.qty_milli <= 0}
                  onChange={(qty_milli) => store().updateLine(l.key, { qty_milli })}
                />
              </td>
              <td className="px-2 py-1.5">
                <MoneyInput
                  aria-label={t.priceOf(l.name)}
                  title={canEditPrice ? undefined : t.priceLocked}
                  value={l.unit_price}
                  disabled={locked || !canEditPrice || l.fixed_total !== undefined}
                  onChange={(unit_price) => store().updateLine(l.key, { unit_price })}
                />
                {l.unit_price !== l.list_price && (
                  <div className="mt-0.5 text-right text-xs text-slate-500 line-through">
                    {formatVnd(l.list_price)}
                  </div>
                )}
              </td>
              <td className="px-2 py-1.5">
                <DiscountCell line={l} disabled={locked || !canDiscount} issue={issue} />
              </td>
              <td className="px-2 py-2 text-right font-medium tabular-nums">
                {formatVnd(view.total)}
              </td>
              <td className="px-1 py-1.5">
                <button
                  type="button"
                  aria-label={t.removeOf(l.name)}
                  disabled={locked}
                  onClick={() => store().removeLine(l.key)}
                  className="rounded p-1.5 text-slate-400 hover:bg-red-50 hover:text-red-600 disabled:opacity-40"
                >
                  <Trash2 size={16} />
                </button>
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}
