import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ArrowLeft } from 'lucide-react';
import { useState } from 'react';
import { Link, useParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { btnSecondary } from '@/components/styles';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateInventory } from '@/lib/api/invalidate';
import { formatDateTime, formatQty, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { StatusBadge } from './PurchaseListPage';
import { formatDay } from './purchaseModel';
import type { PurchaseReturn, PurchaseReturnLine } from './purchaseModel';

const t = vi.purchasing.returnDetail;

function lotText(l: PurchaseReturnLine): string {
  if (!l.lot_id) return '';
  return t.lotText(l.lot_no || t.noLotNo, l.expiry_date ? formatDay(l.expiry_date) : '—');
}

function PurchaseReturnDetailContent() {
  const { id = '' } = useParams();
  const api = useApi();
  const qc = useQueryClient();
  const canOpenOrder = useSession((s) => s.can('purchase.create'));
  const canCancel = useSession((s) => s.can('purchase.complete'));
  const [confirm, setConfirm] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const key = ['purchase-return', id];
  const ret = useQuery({
    queryKey: key,
    queryFn: () => api.get<PurchaseReturn>(`/api/v1/purchase-returns/${id}`),
    retry: false,
  });

  async function cancelReturn() {
    setConfirm(false);
    setCancelling(true);
    setError(null);
    try {
      const done = await api.post<PurchaseReturn>(`/api/v1/purchase-returns/${id}/cancel`);
      invalidateInventory(qc);
      qc.setQueryData(key, done);
      toast.success(t.cancelled(done.code));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setCancelling(false);
    }
  }

  if (ret.isPending) return <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>;
  if (!ret.data) return <p className="p-4 text-red-600">{errorMessage(ret.error)}</p>;
  const r = ret.data;
  // Thiếu `product.view_cost` thì máy chính bỏ hẳn giá và thành tiền khỏi JSON.
  const showPrice = r.total != null || r.lines.some((l) => l.unit_price != null);
  const th = 'px-3 py-2 text-left font-medium text-slate-600';

  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <Link
          to="/purchase-returns"
          aria-label={t.back}
          title={t.back}
          className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
        >
          <ArrowLeft size={16} />
        </Link>
        <h1 className="text-lg font-semibold">{t.title(r.code)}</h1>
        <StatusBadge status={r.status} />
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

      <dl className="grid grid-cols-[max-content_1fr] gap-x-6 gap-y-1.5 rounded-lg bg-white p-3 shadow-sm sm:grid-cols-[max-content_1fr_max-content_1fr]">
        <dt className="text-slate-600">{t.supplier}</dt>
        <dd>{r.supplier_name}</dd>
        <dt className="text-slate-600">{t.order}</dt>
        <dd className="font-mono text-xs leading-5">
          {r.purchase_order_id ? (
            canOpenOrder ? (
              <Link
                to={`/purchases/${r.purchase_order_id}`}
                className="text-blue-700 hover:underline"
              >
                {r.purchase_order_code ?? r.purchase_order_id}
              </Link>
            ) : (
              (r.purchase_order_code ?? r.purchase_order_id)
            )
          ) : (
            <span className="font-sans text-sm text-slate-500">{t.noOrder}</span>
          )}
        </dd>
        <dt className="text-slate-600">{t.refundMethod}</dt>
        <dd>{vi.purchasing.refundMethod[r.refund_method]}</dd>
        <dt className="text-slate-600">{t.note}</dt>
        <dd>{r.note || '—'}</dd>
      </dl>

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-10`}>#</th>
              <th className={th}>{t.product}</th>
              <th className={`${th} w-64`}>{t.lot}</th>
              <th className={`${th} w-32 text-right`}>{t.qty}</th>
              {showPrice && <th className={`${th} w-36 text-right`}>{t.unitPrice}</th>}
              {showPrice && <th className={`${th} w-36 text-right`}>{t.lineTotal}</th>}
            </tr>
          </thead>
          <tbody>
            {r.lines.map((l, i) => (
              <tr key={l.id} className="border-b border-slate-100">
                <td className="px-3 py-2 text-slate-500">{i + 1}</td>
                <td className="px-3 py-2">
                  <div>{l.product_name}</div>
                  <div className="font-mono text-xs text-slate-500">{l.sku}</div>
                </td>
                <td className="px-3 py-2">{lotText(l)}</td>
                <td className="px-3 py-2 text-right">{formatQty(l.qty_milli, l.unit_name)}</td>
                {showPrice && (
                  <td className="px-3 py-2 text-right">
                    {l.unit_price == null ? '—' : formatVnd(l.unit_price)}
                  </td>
                )}
                {showPrice && (
                  <td className="px-3 py-2 text-right font-medium">
                    {l.line_total == null ? '—' : formatVnd(l.line_total)}
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      {(r.total != null || error) && (
        <div className="flex flex-wrap items-center justify-end gap-4 rounded-lg bg-white p-3 shadow-sm">
          {error && (
            <p role="alert" className="mr-auto text-red-600">
              {error}
            </p>
          )}
          {r.total != null && (
            <>
              <span className="text-slate-600">{t.total}</span>
              <span className="text-base font-semibold">{formatVnd(r.total)}</span>
            </>
          )}
        </div>
      )}

      <ConfirmDialog
        open={confirm}
        title={t.cancelConfirm(r.code)}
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

/** Xem phiếu trả cần `purchase.return` hoặc `purchase.complete`; huỷ cần `purchase.complete`. */
export function PurchaseReturnDetailPage() {
  return (
    <RequirePermission perm={['purchase.return', 'purchase.complete']}>
      <PurchaseReturnDetailContent />
    </RequirePermission>
  );
}
