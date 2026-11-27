import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ArrowLeft } from 'lucide-react';
import { useState } from 'react';
import { Link, useParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { btnSecondary } from '@/components/styles';
import { errorMessage, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import { formatDateTime, formatQty, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { SaleStatusBadge } from './InvoiceListPage';
import type { SaleReturn } from './returnModel';

const t = vi.sales.returnDetail;

function SaleReturnDetailContent() {
  const { id = '' } = useParams();
  const api = useApi();
  const qc = useQueryClient();
  const canCancel = useSession((s) => s.can('sale.cancel'));
  const canViewCustomer = useSession((s) => s.can('partner.view'));
  const [confirm, setConfirm] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const key = ['sale-return', id];
  const ret = useQuery({
    queryKey: key,
    queryFn: () => api.get<SaleReturn>(`/api/v1/sale-returns/${id}`),
    retry: false,
  });

  async function cancelReturn() {
    setConfirm(false);
    setCancelling(true);
    setError(null);
    try {
      const done = await api.post<SaleReturn>(`/api/v1/sale-returns/${id}/cancel`);
      qc.setQueryData(key, done);
      invalidateSales(qc);
      toast.success(t.cancelled(done.code));
    } catch (e) {
      // Nguyên văn lý do của máy chính, vd. "không đủ tồn để huỷ phiếu trả".
      setError(reasonMessage(e));
    } finally {
      setCancelling(false);
    }
  }

  if (ret.isPending) return <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>;
  if (!ret.data) return <p className="p-4 text-red-600">{errorMessage(ret.error)}</p>;
  const r = ret.data;
  const showCost = r.lines.some((l) => l.cost_value != null);
  const th = 'px-3 py-2 text-left font-medium text-slate-600';

  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <Link
          to="/sale-returns"
          aria-label={t.back}
          title={t.back}
          className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
        >
          <ArrowLeft size={16} />
        </Link>
        <h1 className="text-lg font-semibold">{t.title(r.code)}</h1>
        <SaleStatusBadge status={r.status} />
        <span className="mr-auto text-slate-500">{t.createdAt(formatDateTime(r.created_at))}</span>
        {r.status === 'completed' && canCancel && (
          <button
            type="button"
            onClick={() => {
              setError(null);
              setConfirm(true);
            }}
            disabled={cancelling}
            className={`${btnSecondary} text-red-600`}
          >
            {t.cancel}
          </button>
        )}
      </div>

      {error && (
        <p role="alert" className="rounded bg-red-50 px-3 py-2 text-red-700">
          {error}
        </p>
      )}

      <dl className="grid grid-cols-[max-content_1fr] gap-x-6 gap-y-1.5 rounded-lg bg-white p-3 shadow-sm sm:grid-cols-[max-content_1fr_max-content_1fr]">
        <dt className="text-slate-600">{t.invoice}</dt>
        <dd className="font-mono text-xs leading-5">
          <Link to={`/invoices/${r.invoice_id}`} className="text-blue-700 hover:underline">
            {r.invoice_code}
          </Link>
        </dd>
        <dt className="text-slate-600">{t.customer}</dt>
        <dd>
          {r.customer_id && canViewCustomer ? (
            <Link
              to={`/customers?id=${encodeURIComponent(r.customer_id)}`}
              className="text-blue-700 hover:underline"
            >
              {r.customer_name ?? r.customer_id}
            </Link>
          ) : (
            (r.customer_name ?? vi.sales.walkIn)
          )}
        </dd>
        <dt className="text-slate-600">{t.refundMethod}</dt>
        <dd>{vi.sales.refundMethod[r.refund_method]}</dd>
        {r.refund_method !== 'debt' && (
          <>
            <dt className="text-slate-600">{t.refundSource}</dt>
            <dd>{r.shift_id ? t.shift : t.storeFund}</dd>
          </>
        )}
        <dt className="text-slate-600">{t.createdBy}</dt>
        <dd>{r.created_by_name ?? '—'}</dd>
        <dt className="text-slate-600">{t.note}</dt>
        <dd>{r.note || '—'}</dd>
        {r.cancelled_at && (
          <>
            <dt className="text-slate-600">{t.cancelledAt}</dt>
            <dd>{formatDateTime(r.cancelled_at)}</dd>
          </>
        )}
      </dl>

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-10`}>#</th>
              <th className={`${th} min-w-[14rem]`}>{t.product}</th>
              <th className={`${th} w-32 text-right`}>{t.qty}</th>
              <th className={`${th} w-36 text-right`}>{t.amount}</th>
              {showCost && <th className={`${th} w-36 text-right`}>{t.cost}</th>}
            </tr>
          </thead>
          <tbody>
            {r.lines.map((l, i) => (
              <tr key={l.id} className="border-b border-slate-100">
                <td className="px-3 py-2 text-slate-500">{i + 1}</td>
                <td className="px-3 py-2">{l.product_name}</td>
                <td className="px-3 py-2 text-right">{formatQty(l.qty_milli, l.unit_name)}</td>
                <td className="px-3 py-2 text-right font-medium">{formatVnd(l.amount)}</td>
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

      <div className="flex items-center justify-end gap-4 rounded-lg bg-white p-3 shadow-sm">
        <span className="text-slate-600">{t.total}</span>
        <span className="text-base font-semibold">{formatVnd(r.total)}</span>
      </div>

      <ConfirmDialog
        open={confirm}
        title={t.cancelTitle(r.code)}
        body={t.cancelBody}
        confirmLabel={t.cancel}
        cancelLabel={t.keep}
        danger
        onConfirm={() => void cancelReturn()}
        onCancel={() => setConfirm(false)}
      />
    </div>
  );
}

/** Xem phiếu trả cần `sale.return` hoặc `sale.sell`; huỷ cần `sale.cancel`. */
export function SaleReturnDetailPage() {
  return (
    <RequirePermission perm={['sale.return', 'sale.sell']}>
      <SaleReturnDetailContent />
    </RequirePermission>
  );
}
