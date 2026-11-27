import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ArrowLeft, Printer, Undo2 } from 'lucide-react';
import { useState } from 'react';
import { Link, useParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { printErrorMessage, printInvoice } from '@/features/pos/printing';
import { formatDay } from '@/features/purchasing/purchaseModel';
import { useWriteLock } from '@/hooks/useWriteLock';
import { errorMessage, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import { formatDateTime, formatQty, formatVnd } from '@/lib/format';
import { canPrint } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { SaleStatusBadge } from './InvoiceListPage';
import { returnable } from './returnModel';
import type { Invoice, InvoiceLine, SaleReturnPage } from './returnModel';

const t = vi.sales.invoiceDetail;

/** Các phần lô đã xuất của dòng; ẩn khi hàng không theo lô (một phần "không rõ lô" duy nhất). */
function lotTexts(l: InvoiceLine): string[] {
  if (l.lots.length === 0 || (l.lots.length === 1 && !l.lots[0]!.lot_id)) return [];
  return l.lots.map((p) => {
    const qty = formatQty(Math.round((p.qty_milli_base * 1000) / l.factor_milli), l.unit_name);
    if (!p.lot_id) return t.unknownLot(qty);
    return t.lot(p.lot_no || t.noLotNo, p.expiry_date ? formatDay(p.expiry_date) : '—', qty);
  });
}

function CancelDialog({
  invoice,
  activeReturns,
  onClose,
  onDone,
}: {
  invoice: Invoice;
  activeReturns: { id: string; code: string }[];
  onClose: () => void;
  onDone: (inv: Invoice) => void;
}) {
  const api = useApi();
  const [reason, setReason] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const writeLocked = useWriteLock();
  const blocked = invoice.active_return_count > 0;

  async function submit() {
    if (reason.trim() === '') {
      setError(t.reasonRequired);
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const done = await api.post<Invoice>(`/api/v1/invoices/${invoice.id}/cancel`, {
        reason: reason.trim(),
      });
      onDone(done);
    } catch (e) {
      // Nguyên văn lý do của máy chính, vd. "huỷ phiếu trả TH000002 trước".
      setError(reasonMessage(e));
      setSaving(false);
    }
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={t.cancelTitle(invoice.code)}
      footer={
        <>
          <button type="button" onClick={onClose} className={btnSecondary}>
            {t.keep}
          </button>
          {!blocked && (
            <button
              type="button"
              onClick={() => void submit()}
              disabled={saving || writeLocked}
              className="rounded bg-red-600 px-4 py-1.5 font-medium text-white hover:bg-red-700 disabled:opacity-50"
            >
              {t.cancel}
            </button>
          )}
        </>
      }
    >
      {blocked ? (
        <div role="alert" className="space-y-2">
          <p className="text-amber-800">{t.hasReturns(invoice.active_return_count)}</p>
          <ul className="list-inside list-disc">
            {activeReturns.map((r) => (
              <li key={r.id}>
                <Link
                  to={`/sale-returns/${r.id}`}
                  className="font-mono text-xs text-blue-700 hover:underline"
                >
                  {r.code}
                </Link>
              </li>
            ))}
          </ul>
        </div>
      ) : (
        <form
          className="space-y-3"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <p className="text-slate-600">{t.cancelBody}</p>
          <Field label={t.reason}>
            <textarea
              autoFocus
              rows={2}
              maxLength={200}
              value={reason}
              onChange={(e) => setReason(e.target.value)}
              className={`${inputCls} ${error === t.reasonRequired ? inputErrCls : ''}`}
            />
          </Field>
          {error && (
            <p role="alert" className="text-red-600">
              {error}
            </p>
          )}
        </form>
      )}
    </Modal>
  );
}

function InvoiceDetailContent() {
  const { id = '' } = useParams();
  const api = useApi();
  const qc = useQueryClient();
  const canSell = useSession((s) => s.can('sale.sell'));
  const canReturn = useSession((s) => s.can('sale.return'));
  const canCancel = useSession((s) => s.can('sale.cancel'));
  const canViewCustomer = useSession((s) => s.can('partner.view'));
  const [cancelling, setCancelling] = useState(false);
  const [printing, setPrinting] = useState(false);

  const key = ['invoice', id];
  const inv = useQuery({
    queryKey: key,
    queryFn: () => api.get<Invoice>(`/api/v1/invoices/${id}`),
    retry: false,
  });
  const returns = useQuery({
    queryKey: ['sale-returns', { invoice_id: id }],
    queryFn: () => api.get<SaleReturnPage>('/api/v1/sale-returns', { invoice_id: id, limit: 200 }),
    enabled: id !== '',
  });

  async function reprint() {
    setPrinting(true);
    try {
      const r = await printInvoice(api, id);
      if (r === 'printed') toast.success(t.printed);
      else if (r === 'not_configured') toast.error(t.notConfigured);
    } catch (e) {
      toast.error(t.printFailed(printErrorMessage(e)));
    } finally {
      setPrinting(false);
    }
  }

  if (inv.isPending) return <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>;
  if (!inv.data) return <p className="p-4 text-red-600">{errorMessage(inv.error)}</p>;
  const r = inv.data;
  const completed = r.status === 'completed';
  const showCost = r.lines.some((l) => l.cost_value != null);
  const anyReturnable = r.lines.some((l) => returnable(l) > 0);
  const retRows = returns.data?.items ?? [];
  const activeReturns = retRows.filter((x) => x.status === 'completed');
  const th = 'px-3 py-2 text-left font-medium text-slate-600';

  return (
    <div className="flex h-full flex-col gap-3 overflow-auto p-4">
      <div className="flex flex-wrap items-center gap-3">
        <Link
          to="/invoices"
          aria-label={t.back}
          title={t.back}
          className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
        >
          <ArrowLeft size={16} />
        </Link>
        <h1 className="text-lg font-semibold">{t.title(r.code)}</h1>
        <SaleStatusBadge status={r.status} />
        <span className="mr-auto text-slate-500">{t.createdAt(formatDateTime(r.created_at))}</span>
        {completed && canSell && canPrint() && (
          <button
            type="button"
            onClick={() => void reprint()}
            disabled={printing}
            className={`${btnSecondary} inline-flex items-center gap-1`}
          >
            <Printer size={14} />
            {t.reprint}
          </button>
        )}
        {completed && canReturn && anyReturnable && (
          <Link
            to={`/sale-returns/new?invoice=${encodeURIComponent(r.id)}`}
            className={`${btnPrimary} inline-flex items-center gap-1`}
          >
            <Undo2 size={14} />
            {t.returnGoods}
          </Link>
        )}
        {completed && canCancel && (
          <button
            type="button"
            onClick={() => setCancelling(true)}
            className={`${btnSecondary} text-red-600`}
          >
            {t.cancel}
          </button>
        )}
      </div>

      <dl className="grid grid-cols-[max-content_1fr] gap-x-6 gap-y-1.5 rounded-lg bg-white p-3 shadow-sm sm:grid-cols-[max-content_1fr_max-content_1fr]">
        <dt className="text-slate-600">{t.customer}</dt>
        <dd>
          {r.customer_id ? (
            canViewCustomer ? (
              <Link
                to={`/customers?id=${encodeURIComponent(r.customer_id)}`}
                className="text-blue-700 hover:underline"
              >
                {r.customer_name ?? r.customer_id}
              </Link>
            ) : (
              r.customer_name
            )
          ) : (
            <span className="text-slate-500">{vi.sales.walkIn}</span>
          )}
          {r.customer_phone && <span className="ml-2 text-slate-500">{r.customer_phone}</span>}
        </dd>
        <dt className="text-slate-600">{t.cashier}</dt>
        <dd>{r.cashier_name ?? '—'}</dd>
        <dt className="text-slate-600">{t.note}</dt>
        <dd>{r.note || '—'}</dd>
        {r.status === 'cancelled' && (
          <>
            <dt className="text-slate-600">{t.cancelReason}</dt>
            <dd className="text-red-700">
              {r.cancel_reason || '—'}
              {r.cancelled_at && (
                <span className="ml-2 text-slate-500">{formatDateTime(r.cancelled_at)}</span>
              )}
            </dd>
          </>
        )}
      </dl>

      <div className="overflow-x-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-10`}>#</th>
              <th className={`${th} min-w-[14rem]`}>{t.product}</th>
              <th className={`${th} w-28 text-right`}>{t.qty}</th>
              <th className={`${th} w-32 text-right`}>{t.unitPrice}</th>
              <th className={`${th} w-28 text-right`}>{t.discount}</th>
              <th className={`${th} w-32 text-right`}>{t.lineTotal}</th>
              {showCost && <th className={`${th} w-32 text-right`}>{t.cost}</th>}
            </tr>
          </thead>
          <tbody>
            {r.lines.map((l, i) => (
              <tr key={l.id} className="border-b border-slate-100 align-top">
                <td className="px-3 py-2 text-slate-500">{i + 1}</td>
                <td className="px-3 py-2">
                  <div>{l.product_name}</div>
                  <div className="font-mono text-xs text-slate-500">{l.sku}</div>
                  {lotTexts(l).map((s) => (
                    <div key={s} className="text-xs text-slate-500">
                      {s}
                    </div>
                  ))}
                  {l.returned_qty_milli > 0 && (
                    <div className="text-xs text-amber-700">
                      {t.returned(formatQty(l.returned_qty_milli, l.unit_name))}
                    </div>
                  )}
                </td>
                <td className="px-3 py-2 text-right">{formatQty(l.qty_milli, l.unit_name)}</td>
                <td className="px-3 py-2 text-right">
                  {formatVnd(l.unit_price)}
                  {l.unit_price !== l.list_price && (
                    <div className="text-xs text-slate-400 line-through">
                      {formatVnd(l.list_price)}
                    </div>
                  )}
                </td>
                <td className="px-3 py-2 text-right">
                  {l.discount > 0 ? formatVnd(l.discount) : ''}
                </td>
                <td className="px-3 py-2 text-right font-medium">{formatVnd(l.line_total)}</td>
                {showCost && (
                  <td className="px-3 py-2 text-right text-slate-600">
                    {l.cost_value == null ? '—' : formatVnd(l.cost_value)}
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      <div className="flex flex-wrap items-start gap-4">
        <section className="min-w-[18rem] flex-1 rounded-lg bg-white p-3 shadow-sm">
          <h2 className="mb-2 font-semibold">{t.returns}</h2>
          {retRows.length === 0 ? (
            <p className="text-slate-500">—</p>
          ) : (
            <ul className="space-y-1">
              {retRows.map((x) => (
                <li key={x.id} className="flex items-center gap-3">
                  <Link
                    to={`/sale-returns/${x.id}`}
                    className="font-mono text-xs text-blue-700 hover:underline"
                  >
                    {x.code}
                  </Link>
                  <span className="text-slate-500">{formatDateTime(x.created_at)}</span>
                  <SaleStatusBadge status={x.status} />
                  <span className="ml-auto">{formatVnd(x.total)}</span>
                </li>
              ))}
            </ul>
          )}
        </section>
        <dl className="grid w-80 grid-cols-[1fr_max-content] gap-y-1.5 rounded-lg bg-white p-3 shadow-sm">
          <dt className="text-slate-600">{t.subtotal}</dt>
          <dd className="text-right">{formatVnd(r.subtotal)}</dd>
          <dt className="text-slate-600">{t.invoiceDiscount}</dt>
          <dd className="text-right">{r.discount > 0 ? `-${formatVnd(r.discount)}` : '0đ'}</dd>
          <dt className="font-semibold">{t.total}</dt>
          <dd className="text-right text-base font-semibold">{formatVnd(r.total)}</dd>
          {r.paid_cash > 0 && (
            <>
              <dt className="text-slate-600">{t.paidCash}</dt>
              <dd className="text-right">{formatVnd(r.paid_cash)}</dd>
            </>
          )}
          {r.paid_transfer > 0 && (
            <>
              <dt className="text-slate-600">{t.paidTransfer}</dt>
              <dd className="text-right">{formatVnd(r.paid_transfer)}</dd>
            </>
          )}
          {r.change_amount > 0 && (
            <>
              <dt className="text-slate-600">{t.change}</dt>
              <dd className="text-right">{formatVnd(r.change_amount)}</dd>
            </>
          )}
          {r.debt_amount > 0 && (
            <>
              <dt className="text-amber-700">{t.debtAmount}</dt>
              <dd className="text-right text-amber-700">{formatVnd(r.debt_amount)}</dd>
            </>
          )}
        </dl>
      </div>

      {cancelling && (
        <CancelDialog
          invoice={r}
          activeReturns={activeReturns}
          onClose={() => setCancelling(false)}
          onDone={(done) => {
            setCancelling(false);
            qc.setQueryData(key, done);
            invalidateSales(qc);
            toast.success(t.cancelled(done.code));
          }}
        />
      )}
    </div>
  );
}

/** Xem hoá đơn cần `sale.sell` hoặc `sale.return`; huỷ cần `sale.cancel`. */
export function InvoiceDetailPage() {
  return (
    <RequirePermission perm={['sale.sell', 'sale.return']}>
      <InvoiceDetailContent />
    </RequirePermission>
  );
}
