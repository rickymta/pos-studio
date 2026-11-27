import { useInfiniteQuery, useQuery, useQueryClient } from '@tanstack/react-query';
import { Plus, Search } from 'lucide-react';
import { useState } from 'react';
import { useNavigate } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import type { SupplierPage } from '@/features/catalog/productModel';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { formatDate, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import type { Purchase, PurchasePage, PurchaseStatus } from './purchaseModel';

const t = vi.purchasing.list;
const PAGE_SIZE = 50;
const STATUSES: PurchaseStatus[] = ['draft', 'completed', 'cancelled'];

const badgeCls: Record<PurchaseStatus, string> = {
  draft: 'bg-amber-50 text-amber-700',
  completed: 'bg-emerald-50 text-emerald-700',
  cancelled: 'bg-slate-100 text-slate-500',
};

export function StatusBadge({ status }: { status: PurchaseStatus }) {
  return (
    <span className={`rounded px-2 py-0.5 text-xs font-medium ${badgeCls[status]}`}>
      {vi.purchasing.status[status]}
    </span>
  );
}

function PurchaseListContent() {
  const api = useApi();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const canViewCost = useSession((s) => s.can('product.view_cost'));
  const [search, setSearch] = useState('');
  const q = useDebouncedValue(search.trim(), 250);
  const [status, setStatus] = useState<PurchaseStatus | ''>('');
  const [supplierId, setSupplierId] = useState('');
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const [creating, setCreating] = useState(false);

  const suppliers = useQuery({
    queryKey: ['suppliers', { picker: true }],
    queryFn: () => api.get<SupplierPage>('/api/v1/suppliers', { limit: 200 }),
    retry: false,
  });

  const filters = { q, status, supplier_id: supplierId, from, to };
  const list = useInfiniteQuery({
    queryKey: ['purchases', filters],
    queryFn: ({ pageParam }) =>
      api.get<PurchasePage>('/api/v1/purchases', {
        ...filters,
        cursor: pageParam,
        limit: PAGE_SIZE,
      }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (p) => p.next_cursor ?? undefined,
  });
  const rows = list.data?.pages.flatMap((p) => p.items) ?? [];

  async function create() {
    setCreating(true);
    try {
      const o = await api.post<Purchase>('/api/v1/purchases', {});
      qc.setQueryData(['purchase', o.id], o);
      void qc.invalidateQueries({ queryKey: ['purchases'] });
      void navigate(`/purchases/${o.id}`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setCreating(false);
    }
  }

  const th = 'px-3 py-2 text-left font-medium text-slate-600';
  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="mr-auto text-lg font-semibold">{t.title}</h1>
        <button
          type="button"
          onClick={() => void create()}
          disabled={creating}
          className={`${btnPrimary} inline-flex items-center gap-1`}
        >
          <Plus size={14} />
          {t.create}
        </button>
      </div>
      <div className="flex flex-wrap items-center gap-3">
        <div className="relative w-64">
          <Search size={14} className="absolute top-2.5 left-2.5 text-slate-400" />
          <input
            type="search"
            aria-label={vi.catalog.common.search}
            placeholder={t.searchPlaceholder}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            className={`${inputCls} pl-8`}
          />
        </div>
        <select
          aria-label={t.status}
          value={status}
          onChange={(e) => setStatus(e.target.value as PurchaseStatus | '')}
          className={`${inputCls} w-48`}
        >
          <option value="">{`${t.status}: ${vi.catalog.common.all}`}</option>
          {STATUSES.map((s) => (
            <option key={s} value={s}>
              {vi.purchasing.status[s]}
            </option>
          ))}
        </select>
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
        <label className="flex items-center gap-2">
          <span className="text-slate-600">{t.from}</span>
          <input
            type="date"
            value={from}
            max={to || undefined}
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
            onChange={(e) => setTo(e.target.value)}
            className={`${inputCls} w-40`}
          />
        </label>
      </div>

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-32`}>{t.code}</th>
              <th className={`${th} w-32`}>{t.createdAt}</th>
              <th className={th}>{t.supplier}</th>
              <th className={`${th} w-36`}>{t.status}</th>
              <th className={`${th} w-24 text-right`}>{t.lineCount}</th>
              {canViewCost && <th className={`${th} w-36 text-right`}>{t.total}</th>}
              <th className={`${th} w-32`}>{t.completedAt}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((p) => (
              <tr
                key={p.id}
                tabIndex={0}
                onClick={() => void navigate(`/purchases/${p.id}`)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') void navigate(`/purchases/${p.id}`);
                }}
                className="cursor-pointer border-b border-slate-100 hover:bg-blue-50 focus:bg-blue-50 focus:outline-none"
              >
                <td className="px-3 py-2 font-mono text-xs">{p.code}</td>
                <td className="px-3 py-2">{formatDate(p.created_at)}</td>
                <td className="px-3 py-2">{p.supplier_name ?? '—'}</td>
                <td className="px-3 py-2">
                  <StatusBadge status={p.status} />
                </td>
                <td className="px-3 py-2 text-right">{p.line_count}</td>
                {canViewCost && (
                  <td className="px-3 py-2 text-right">
                    {p.total == null ? '—' : formatVnd(p.total)}
                  </td>
                )}
                <td className="px-3 py-2">{p.completed_at ? formatDate(p.completed_at) : ''}</td>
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

export function PurchaseListPage() {
  return (
    <RequirePermission perm="purchase.create">
      <PurchaseListContent />
    </RequirePermission>
  );
}
