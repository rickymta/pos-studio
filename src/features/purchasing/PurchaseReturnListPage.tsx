import { useInfiniteQuery, useQuery } from '@tanstack/react-query';
import { Plus } from 'lucide-react';
import { useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import type { SupplierPage } from '@/features/catalog/productModel';
import { useApi } from '@/lib/api/hooks';
import { formatDate, formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { StatusBadge } from './PurchaseListPage';
import type { PurchaseReturnPage } from './purchaseModel';

const t = vi.purchasing.returnList;
const PAGE_SIZE = 50;

function PurchaseReturnListContent() {
  const api = useApi();
  const navigate = useNavigate();
  const canViewCost = useSession((s) => s.can('product.view_cost'));
  const canCreate = useSession((s) => s.can('purchase.return'));
  const [supplierId, setSupplierId] = useState('');

  const suppliers = useQuery({
    queryKey: ['suppliers', { picker: true }],
    queryFn: () => api.get<SupplierPage>('/api/v1/suppliers', { limit: 200 }),
    retry: false,
  });

  const filters = { supplier_id: supplierId };
  const list = useInfiniteQuery({
    queryKey: ['purchase-returns', filters],
    queryFn: ({ pageParam }) =>
      api.get<PurchaseReturnPage>('/api/v1/purchase-returns', {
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
          <Link
            to="/purchase-returns/new"
            className={`${btnPrimary} inline-flex items-center gap-1`}
          >
            <Plus size={14} />
            {t.create}
          </Link>
        )}
      </div>
      <div className="flex flex-wrap items-center gap-3">
        <select
          aria-label={t.supplier}
          value={supplierId}
          onChange={(e) => setSupplierId(e.target.value)}
          className={`${inputCls} w-56`}
        >
          <option value="">{`${t.supplier}: ${vi.catalog.common.all}`}</option>
          {(suppliers.data?.items ?? []).map((s) => (
            <option key={s.id} value={s.id}>
              {s.name}
            </option>
          ))}
        </select>
      </div>

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-32`}>{t.code}</th>
              <th className={`${th} w-32`}>{t.createdAt}</th>
              <th className={th}>{t.supplier}</th>
              <th className={`${th} w-32`}>{t.order}</th>
              <th className={`${th} w-36`}>{t.refundMethod}</th>
              <th className={`${th} w-36`}>{t.status}</th>
              <th className={`${th} w-24 text-right`}>{t.lineCount}</th>
              {canViewCost && <th className={`${th} w-36 text-right`}>{t.total}</th>}
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr
                key={r.id}
                tabIndex={0}
                onClick={() => void navigate(`/purchase-returns/${r.id}`)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') void navigate(`/purchase-returns/${r.id}`);
                }}
                className="cursor-pointer border-b border-slate-100 hover:bg-blue-50 focus:bg-blue-50 focus:outline-none"
              >
                <td className="px-3 py-2 font-mono text-xs">{r.code}</td>
                <td className="px-3 py-2">{formatDate(r.created_at)}</td>
                <td className="px-3 py-2">{r.supplier_name}</td>
                <td className="px-3 py-2 font-mono text-xs">{r.purchase_order_code ?? ''}</td>
                <td className="px-3 py-2">{vi.purchasing.refundMethod[r.refund_method]}</td>
                <td className="px-3 py-2">
                  <StatusBadge status={r.status} />
                </td>
                <td className="px-3 py-2 text-right">{r.line_count}</td>
                {canViewCost && (
                  <td className="px-3 py-2 text-right">
                    {r.total == null ? '—' : formatVnd(r.total)}
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
        {list.isPending && <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>}
        {list.isError && <p className="p-4 text-red-600">{vi.catalog.common.loadFailed}</p>}
        {!list.isPending && !list.isError && rows.length === 0 && (
          <p className="p-4 text-slate-500">{vi.catalog.common.empty}</p>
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

/** Xem phiếu trả cần `purchase.return` hoặc `purchase.complete` (khớp quyền đọc ở máy chính). */
export function PurchaseReturnListPage() {
  return (
    <RequirePermission perm={['purchase.return', 'purchase.complete']}>
      <PurchaseReturnListContent />
    </RequirePermission>
  );
}
