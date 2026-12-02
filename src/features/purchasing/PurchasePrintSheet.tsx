// Phiếu nhập hàng khổ A4 (T23), in qua hộp thoại của hệ điều hành. Giá chỉ in khi DTO có giá
// (người xem có `product.view_cost`); máy chính bỏ hẳn các trường tiền nếu thiếu quyền.
import { formatDate, formatDateTime, formatQty, formatVnd } from '@/lib/format';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';
import { formatDay } from './purchaseModel';
import type { Purchase } from './purchaseModel';

type StoreInfo = components['schemas']['StoreInfoDto'];

const t = vi.purchasing.print;
const cell = 'border border-black px-1.5 py-1 align-top';
const num = `${cell} text-right tabular-nums whitespace-nowrap`;

/** DTO có giá không (thiếu `product.view_cost` thì các trường tiền vắng hẳn). */
function purchaseHasPrices(o: Purchase): boolean {
  return o.subtotal != null || o.lines.some((l) => l.unit_price != null);
}

function lotText(l: Purchase['lines'][number]): string {
  return [l.lot_no, l.expiry_date ? formatDay(l.expiry_date) : null].filter(Boolean).join(' · ');
}

export function PurchasePrintSheet({
  order: o,
  store,
  printedAt = new Date(),
}: {
  order: Purchase;
  store?: StoreInfo | null;
  printedAt?: Date;
}) {
  const prices = purchaseHasPrices(o);
  const showLot = o.lines.some((l) => l.track_lot || l.lot_no || l.expiry_date);
  const showDiscount = prices && o.lines.some((l) => (l.discount ?? 0) !== 0);
  const subtotal = o.subtotal ?? 0;
  const discount = o.discount ?? 0;
  return (
    <div className="print-page text-[10.5pt] leading-snug text-black" data-testid="purchase-sheet">
      <header className="flex items-start justify-between gap-4">
        <div>
          {store && <div className="text-[13pt] font-bold">{store.name}</div>}
          {store?.address && <div>{store.address}</div>}
          {store?.phone && <div>{store.phone}</div>}
        </div>
        <div className="text-right">
          <div>{`${t.code}: ${o.code}`}</div>
          <div>{`${t.date}: ${formatDate(o.created_at)}`}</div>
          {o.completed_at && <div>{`${t.completedAt}: ${formatDateTime(o.completed_at)}`}</div>}
        </div>
      </header>
      <h1 className="mt-4 text-center text-[16pt] font-bold">{t.title}</h1>
      {o.status !== 'completed' && (
        <p className="text-center text-[12pt] font-semibold">
          {o.status === 'draft' ? t.draft : t.cancelled}
        </p>
      )}
      <div className="mt-3 mb-3 space-y-0.5">
        <div>{`${t.supplier}: ${o.supplier_name ?? ''}`}</div>
        <div>{`${t.createdBy}: ${o.created_by_name ?? ''}`}</div>
        {o.note && <div>{`${t.note}: ${o.note}`}</div>}
      </div>

      <table className="w-full border-collapse">
        <thead>
          <tr className="bg-slate-100">
            <th className={`${cell} w-8 text-center`}>{t.index}</th>
            <th className={`${cell} text-left`}>{t.product}</th>
            <th className={`${cell} text-left`}>{t.unit}</th>
            <th className={`${cell} text-right`}>{t.qty}</th>
            {showLot && <th className={`${cell} text-left`}>{t.lot}</th>}
            {prices && <th className={`${cell} text-right`}>{t.unitPrice}</th>}
            {showDiscount && <th className={`${cell} text-right`}>{t.discount}</th>}
            {prices && <th className={`${cell} text-right`}>{t.lineTotal}</th>}
          </tr>
        </thead>
        <tbody>
          {o.lines.map((l, i) => (
            <tr key={l.id} className="break-inside-avoid">
              <td className={`${cell} text-center`}>{i + 1}</td>
              <td className={cell}>
                <div>{l.product_name}</div>
                <div className="text-[9pt]">{l.sku}</div>
              </td>
              <td className={cell}>{l.unit_name}</td>
              <td className={num}>{formatQty(l.qty_milli, '').trim()}</td>
              {showLot && <td className={cell}>{lotText(l)}</td>}
              {prices && <td className={num}>{formatVnd(l.unit_price ?? 0)}</td>}
              {showDiscount && <td className={num}>{formatVnd(l.discount ?? 0)}</td>}
              {prices && <td className={num}>{formatVnd(l.line_total ?? 0)}</td>}
            </tr>
          ))}
        </tbody>
      </table>

      {prices && (
        <table className="mt-3 ml-auto">
          <tbody>
            <tr>
              <td className="py-0.5 pr-6">{t.subtotal}</td>
              <td className="py-0.5 text-right tabular-nums">{formatVnd(subtotal)}</td>
            </tr>
            {discount !== 0 && (
              <tr>
                <td className="py-0.5 pr-6">{t.orderDiscount}</td>
                <td className="py-0.5 text-right tabular-nums">{formatVnd(-discount)}</td>
              </tr>
            )}
            <tr className="font-semibold">
              <td className="py-0.5 pr-6">{t.total}</td>
              <td className="py-0.5 text-right tabular-nums">
                {formatVnd(o.total ?? subtotal - discount)}
              </td>
            </tr>
            <tr>
              <td className="py-0.5 pr-6">{t.paid}</td>
              <td className="py-0.5 text-right tabular-nums">{formatVnd(o.paid ?? 0)}</td>
            </tr>
            <tr className="font-semibold">
              <td className="py-0.5 pr-6">{t.debt}</td>
              <td className="py-0.5 text-right tabular-nums">{formatVnd(o.debt ?? 0)}</td>
            </tr>
          </tbody>
        </table>
      )}

      <div className="mt-8 grid grid-cols-3 text-center">
        {[t.signCreator, t.signDeliverer, t.signKeeper].map((who) => (
          <div key={who}>
            <div className="font-semibold">{who}</div>
            <div className="text-[9pt] italic">{vi.print.signHint}</div>
            <div className="h-20" />
          </div>
        ))}
      </div>
      <p className="mt-2 text-right text-[8pt]">{formatDateTime(printedAt.toISOString())}</p>
    </div>
  );
}
