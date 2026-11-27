import { useInfiniteQuery } from '@tanstack/react-query';
import { Plus, X } from 'lucide-react';
import { useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { useApi } from '@/lib/api/hooks';
import { formatDateTime, formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { SaleStatusBadge } from './InvoiceListPage';
import { todayLocal } from './returnModel';
import type { SaleReturnPage } from './returnModel';

const t = vi.sales.returnList;
const PAGE_SIZE = 50;

function SaleReturnListContent() {
  const api = useApi();
  const navigate = useNavigate();
  const canCreate = useSession((s) => s.can('sale.return'));
  const [params, setParams] = useSearchParams();
  const invoiceId = params.get('invoice_id') ?? '';
  const [from, setFrom] = useState(todayLocal);
  const [to, setTo] = useState(todayLocal);

  // Lọc theo một hoá đơn thì lấy mọi ngày.
  const filters = invoiceId
    ? { invoice_id: invoiceId, from: '', to: '' }
    : { invoice_id: '', from, to };
  const list = useInfiniteQuery({
    queryKey: ['sale-returns', filters],
    queryFn: ({ pageParam }) =>
      api.get<SaleReturnPage>('/api/v1/sale-returns', {
        ...filters,
        cursor: pageParam,
        limit: PAGE_SIZE,
      }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (p) => p.next_cursor ?? undefined,
  });
  const rows = list.data?.pages.flatMap((p) => p.items) ?? [];

  const th = 'px-3 py-2 text-left font-medium text-slate-600';
  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="mr-auto text-lg font-semibold">{t.title}</h1>
        {canCreate && (
          <Link to="/sale-returns/new" className={`${btnPrimary} inline-flex items-center gap-1`}>
            <Plus size={14} />
            {t.create}
          </Link>
        )}
      </div>
      <div className="flex flex-wrap items-center gap-3">
        <label className="flex items-center gap-2">
          <span className="text-slate-600">{t.from}</span>
          <input
            type="date"
            value={from}
            max={to || undefined}
            disabled={invoiceId !== ''}
            onChange={(e) => setFrom(e.target.value)}
            className={`${inputCls} w-40`}
          />
        </label>
        <label className="flex items-center gap-2">
          <span className="text-slate-600">{t.to}</span>
          <input
            type="date"
            value={to}
            min={from || undefined}
            disabled={invoiceId !== ''}
            onChange={(e) => setTo(e.target.value)}
            className={`${inputCls} w-40`}
          />
        </label>
        {invoiceId && (
          <span className="inline-flex items-center gap-1 rounded bg-blue-50 px-2 py-1 text-blue-800">
            {t.invoiceFilter}
            <button
              type="button"
              aria-label={t.clearInvoice}
              title={t.clearInvoice}
              onClick={() => {
                params.delete('invoice_id');
                setParams(params, { replace: true });
              }}
              className="rounded p-0.5 hover:bg-blue-100"
            >
              <X size={12} />
            </button>
          </span>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-32`}>{t.code}</th>
              <th className={`${th} w-40`}>{t.createdAt}</th>
              <th className={`${th} w-32`}>{t.invoice}</th>
              <th className={th}>{t.customer}</th>
              <th className={`${th} w-36`}>{t.refundMethod}</th>
              <th className={`${th} w-28`}>{t.status}</th>
              <th className={`${th} w-20 text-right`}>{t.lineCount}</th>
              <th className={`${th} w-32 text-right`}>{t.total}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr
                key={r.id}
                tabIndex={0}
                onClick={() => void navigate(`/sale-returns/${r.id}`)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && e.target === e.currentTarget)
                    void navigate(`/sale-returns/${r.id}`);
                }}
                className="cursor-pointer border-b border-slate-100 hover:bg-blue-50 focus:bg-blue-50 focus:outline-none"
              >
                <td className="px-3 py-2 font-mono text-xs">
                  <Link
                    to={`/sale-returns/${r.id}`}
                    onClick={(e) => e.stopPropagation()}
                    className="text-blue-700 hover:underline"
                  >
                    {r.code}
                  </Link>
                </td>
                <td className="px-3 py-2">{formatDateTime(r.created_at)}</td>
                <td className="px-3 py-2 font-mono text-xs">
                  <Link
                    to={`/invoices/${r.invoice_id}`}
                    onClick={(e) => e.stopPropagation()}
                    className="text-blue-700 hover:underline"
                  >
                    {r.invoice_code}
                  </Link>
                </td>
                <td className="px-3 py-2">{r.customer_name ?? vi.sales.walkIn}</td>
                <td className="px-3 py-2">{vi.sales.refundMethod[r.refund_method]}</td>
                <td className="px-3 py-2">
                  <SaleStatusBadge status={r.status} />
                </td>
                <td className="px-3 py-2 text-right">{r.line_count}</td>
                <td className="px-3 py-2 text-right font-medium">{formatVnd(r.total)}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {list.isPending && <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>}
        {list.isError && <p className="p-4 text-red-600">{vi.catalog.common.loadFailed}</p>}
        {!list.isPending && !list.isError && rows.length === 0 && (
          <p className="p-4 text-slate-500">{t.noResults}</p>
        )}
        {list.hasNextPage && (
          <div className="p-3 text-center">
            <button
              type="button"
              onClick={() => void list.fetchNextPage()}
              disabled={list.isFetchingNextPage}
              className={btnSecondary}
            >
              {vi.catalog.common.loadMore}
            </button>
          </div>
        )}
      </div>
    </div>
  );
}

/** Xem phiếu trả cần `sale.return` hoặc `sale.sell` (khớp quyền đọc ở máy chính). */
export function SaleReturnListPage() {
  return (
    <RequirePermission perm={['sale.return', 'sale.sell']}>
      <SaleReturnListContent />
    </RequirePermission>
  );
}
