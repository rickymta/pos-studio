import { useInfiniteQuery, useQueryClient } from '@tanstack/react-query';
import { HandCoins, Pencil, Plus, Search, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { useSearchParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import type { components } from '@/lib/api/schema';
import { formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { CollectDebtDialog } from './CollectDebtDialog';
import { CustomerDrawer } from './CustomerDrawer';
import type { Customer } from './CustomerDrawer';

type CustomerPage = components['schemas']['CustomerPage'];

const t = vi.customers;
const PAGE_SIZE = 50;

function CustomersContent() {
  const api = useApi();
  const qc = useQueryClient();
  const canEdit = useSession((s) => s.can('partner.edit'));
  const canDebt = useSession((s) => s.can('partner.debt'));
  const [params, setParams] = useSearchParams();
  // Ngăn chi tiết theo `?id=` để trang khác (hoá đơn, phiếu trả) link thẳng tới khách.
  const detailId = params.get('id');
  const [creating, setCreating] = useState(false);
  const [search, setSearch] = useState('');
  const q = useDebouncedValue(search.trim(), 250);
  const [debtOnly, setDebtOnly] = useState(false);
  const [collecting, setCollecting] = useState<Customer | null>(null);
  const [toDelete, setToDelete] = useState<Customer | null>(null);

  const filters = { q, with_debt_only: debtOnly || undefined };
  const list = useInfiniteQuery({
    queryKey: ['customers', filters],
    queryFn: ({ pageParam }) =>
      api.get<CustomerPage>('/api/v1/customers', {
        ...filters,
        cursor: pageParam,
        limit: PAGE_SIZE,
      }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (p) => p.next_cursor ?? undefined,
  });
  const rows = list.data?.pages.flatMap((p) => p.items) ?? [];

  function openDetail(id: string | null) {
    if (id) setParams({ id }, { replace: true });
    else {
      params.delete('id');
      setParams(params, { replace: true });
    }
  }

  async function remove(c: Customer) {
    setToDelete(null);
    try {
      await api.del(`/api/v1/customers/${c.id}`);
      toast.success(vi.catalog.common.deleted);
      if (detailId === c.id) openDetail(null);
      invalidateSales(qc);
    } catch (e) {
      // Còn công nợ: máy chính chặn, hiện nguyên văn lý do.
      toast.error(reasonMessage(e));
    }
  }

  const th = 'px-3 py-2 text-left font-medium text-slate-600';
  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="mr-auto text-lg font-semibold">{t.title}</h1>
        <div className="relative w-80">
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
        <label className="flex cursor-pointer items-center gap-2">
          <input
            type="checkbox"
            checked={debtOnly}
            onChange={(e) => setDebtOnly(e.target.checked)}
          />
          {t.debtOnly}
        </label>
        {canEdit && (
          <button
            type="button"
            onClick={() => setCreating(true)}
            className={`${btnPrimary} inline-flex items-center gap-1`}
          >
            <Plus size={14} />
            {t.add}
          </button>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-28`}>{t.code}</th>
              <th className={th}>{t.name}</th>
              <th className={`${th} w-36`}>{t.phone}</th>
              <th className={th}>{t.address}</th>
              <th className={`${th} w-32 text-right`}>{t.debt}</th>
              <th className="w-28" />
            </tr>
          </thead>
          <tbody>
            {rows.map((c) => (
              <tr
                key={c.id}
                tabIndex={0}
                onClick={() => openDetail(c.id)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && e.target === e.currentTarget) openDetail(c.id);
                }}
                className="cursor-pointer border-b border-slate-100 hover:bg-slate-50 focus:bg-blue-50 focus:outline-none"
              >
                <td className="px-3 py-2 font-mono text-xs">{c.code}</td>
                <td className="px-3 py-2">{c.name}</td>
                <td className="px-3 py-2">{c.phone}</td>
                <td className="px-3 py-2">{c.address}</td>
                <td
                  className={`px-3 py-2 text-right ${c.debt_balance > 0 ? 'font-medium text-amber-700' : ''}`}
                >
                  {formatVnd(c.debt_balance)}
                </td>
                <td className="px-3 py-1 text-right" onClick={(e) => e.stopPropagation()}>
                  {canDebt && (
                    <button
                      type="button"
                      aria-label={`${t.collect}: ${c.name}`}
                      title={t.collect}
                      onClick={() => setCollecting(c)}
                      className="rounded p-1.5 text-emerald-700 hover:bg-emerald-50"
                    >
                      <HandCoins size={14} />
                    </button>
                  )}
                  {canEdit && (
                    <>
                      <button
                        type="button"
                        aria-label={`${vi.catalog.common.edit}: ${c.name}`}
                        onClick={() => openDetail(c.id)}
                        className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
                      >
                        <Pencil size={14} />
                      </button>
                      <button
                        type="button"
                        aria-label={`${vi.catalog.common.delete}: ${c.name}`}
                        onClick={() => setToDelete(c)}
                        className="rounded p-1.5 text-red-600 hover:bg-red-50"
                      >
                        <Trash2 size={14} />
                      </button>
                    </>
                  )}
                </td>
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

      {creating && (
        <CustomerDrawer
          customerId={null}
          onClose={() => setCreating(false)}
          onSaved={(c) => openDetail(c.id)}
        />
      )}
      {detailId && !creating && (
        <CustomerDrawer
          key={detailId}
          customerId={detailId}
          onClose={() => openDetail(null)}
          onCollect={canDebt ? setCollecting : undefined}
        />
      )}
      {collecting && (
        <CollectDebtDialog customer={collecting} onClose={() => setCollecting(null)} />
      )}
      <ConfirmDialog
        open={toDelete !== null}
        title={toDelete ? t.deleteConfirm(toDelete.name) : ''}
        body={t.deleteBody}
        danger
        confirmLabel={vi.catalog.common.delete}
        onConfirm={() => toDelete && void remove(toDelete)}
        onCancel={() => setToDelete(null)}
      />
    </div>
  );
}

export function CustomersPage() {
  return (
    <RequirePermission perm="partner.view">
      <CustomersContent />
    </RequirePermission>
  );
}
