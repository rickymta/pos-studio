import { useInfiniteQuery, useQuery, useQueryClient } from '@tanstack/react-query';
import { Plus } from 'lucide-react';
import { useState } from 'react';
import { useNavigate } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { flattenCategories } from '@/features/catalog/categoryTree';
import type { Category, Industry } from '@/features/catalog/productModel';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { formatDate, formatDateTime } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import type { CreateStocktake, Stocktake, StocktakePage, StocktakeStatus } from './stocktakeModel';

const t = vi.stocktake.list;
const PAGE_SIZE = 50;
const STATUSES: StocktakeStatus[] = ['counting', 'balanced', 'cancelled'];

const badgeCls: Record<StocktakeStatus, string> = {
  counting: 'bg-amber-50 text-amber-700',
  balanced: 'bg-emerald-50 text-emerald-700',
  cancelled: 'bg-slate-100 text-slate-500',
};

export function StocktakeStatusBadge({ status }: { status: StocktakeStatus }) {
  return (
    <span className={`rounded px-2 py-0.5 text-xs font-medium ${badgeCls[status]}`}>
      {vi.stocktake.status[status]}
    </span>
  );
}

function CreateDialog({ onClose }: { onClose: () => void }) {
  const api = useApi();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [scope, setScope] = useState('');
  const [categoryId, setCategoryId] = useState('');
  const [saving, setSaving] = useState(false);
  const industries = useQuery({
    queryKey: ['industries'],
    queryFn: () => api.get<Industry[]>('/api/v1/industries'),
    retry: false,
  });
  const categories = useQuery({
    queryKey: ['categories'],
    queryFn: () => api.get<Category[]>('/api/v1/categories'),
    retry: false,
  });

  async function create() {
    setSaving(true);
    try {
      const body: CreateStocktake = {
        scope_note: scope.trim() || null,
        category_id: categoryId || null,
      };
      const st = await api.post<Stocktake>('/api/v1/stocktakes', body);
      qc.setQueryData(['stocktake', st.id], st);
      void qc.invalidateQueries({ queryKey: ['stocktakes'] });
      void navigate(`/stocktakes/${st.id}`);
    } catch (e) {
      toast.error(errorMessage(e));
      setSaving(false);
    }
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={t.newTitle}
      footer={
        <>
          <button type="button" onClick={onClose} className={btnSecondary}>
            {vi.common.cancel}
          </button>
          <button
            type="button"
            onClick={() => void create()}
            disabled={saving}
            className={btnPrimary}
          >
            {t.create}
          </button>
        </>
      }
    >
      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        <Field label={t.scopeNote}>
          <input
            autoFocus
            value={scope}
            maxLength={200}
            onChange={(e) => setScope(e.target.value)}
            className={inputCls}
          />
        </Field>
        <Field label={t.category} hint={t.categoryHint}>
          <select
            value={categoryId}
            onChange={(e) => setCategoryId(e.target.value)}
            className={inputCls}
          >
            <option value="">{t.freeScan}</option>
            {(industries.data ?? []).map((ind) => (
              <optgroup key={ind.id} label={ind.name}>
                {flattenCategories(
                  (categories.data ?? []).filter((c) => c.industry_id === ind.id),
                ).map(({ category, depth }) => (
                  <option key={category.id} value={category.id}>
                    {`${'— '.repeat(depth)}${category.name}`}
                  </option>
                ))}
              </optgroup>
            ))}
          </select>
        </Field>
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}

function StocktakeListContent() {
  const api = useApi();
  const navigate = useNavigate();
  const [status, setStatus] = useState<StocktakeStatus | ''>('');
  const [creating, setCreating] = useState(false);

  const list = useInfiniteQuery({
    queryKey: ['stocktakes', { status }],
    queryFn: ({ pageParam }) =>
      api.get<StocktakePage>('/api/v1/stocktakes', {
        status,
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
        <select
          aria-label={t.status}
          value={status}
          onChange={(e) => setStatus(e.target.value as StocktakeStatus | '')}
          className={`${inputCls} w-48`}
        >
          <option value="">{`${t.status}: ${vi.catalog.common.all}`}</option>
          {STATUSES.map((s) => (
            <option key={s} value={s}>
              {vi.stocktake.status[s]}
            </option>
          ))}
        </select>
        <button
          type="button"
          onClick={() => setCreating(true)}
          className={`${btnPrimary} inline-flex items-center gap-1`}
        >
          <Plus size={14} />
          {t.create}
        </button>
      </div>

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-32`}>{t.code}</th>
              <th className={`${th} w-32`}>{t.createdAt}</th>
              <th className={`${th} w-36`}>{t.status}</th>
              <th className={`${th} w-28 text-right`}>{t.lineCount}</th>
              <th className={`${th} w-28 text-right`}>{t.countedCount}</th>
              <th className={th}>{t.balancedAt}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((s) => (
              <tr
                key={s.id}
                tabIndex={0}
                onClick={() => void navigate(`/stocktakes/${s.id}`)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') void navigate(`/stocktakes/${s.id}`);
                }}
                className="cursor-pointer border-b border-slate-100 hover:bg-blue-50 focus:bg-blue-50 focus:outline-none"
              >
                <td className="px-3 py-2 font-mono text-xs">{s.code}</td>
                <td className="px-3 py-2">{formatDate(s.created_at)}</td>
                <td className="px-3 py-2">
                  <StocktakeStatusBadge status={s.status} />
                </td>
                <td className="px-3 py-2 text-right">{s.line_count}</td>
                <td className="px-3 py-2 text-right">{s.counted_count}</td>
                <td className="px-3 py-2">{s.balanced_at ? formatDateTime(s.balanced_at) : ''}</td>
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

      {creating && <CreateDialog onClose={() => setCreating(false)} />}
    </div>
  );
}

export function StocktakeListPage() {
  return (
    <RequirePermission perm="stocktake.count">
      <StocktakeListContent />
    </RequirePermission>
  );
}
