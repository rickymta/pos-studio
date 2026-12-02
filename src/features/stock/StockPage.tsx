import { useInfiniteQuery, useQuery } from '@tanstack/react-query';
import { useVirtualizer } from '@tanstack/react-virtual';
import { Download, Search } from 'lucide-react';
import { Tabs } from 'radix-ui';
import { useEffect, useRef, useState } from 'react';
import { useSearchParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { btnSecondary, inputCls } from '@/components/styles';
import { flattenCategories } from '@/features/catalog/categoryTree';
import { ProductForm } from '@/features/catalog/ProductForm';
import type { ProductTab } from '@/features/catalog/ProductForm';
import type { Category, Industry } from '@/features/catalog/productModel';
import { formatDay } from '@/features/purchasing/purchaseModel';
import { useBarcodeScanner } from '@/hooks/useBarcodeScanner';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { saveDownload } from '@/lib/api/client';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { formatQty, formatStockQty, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { unitsOf } from './stockModel';
import type { ExpiringLot, StockPage as StockPageDto } from './stockModel';

const t = vi.stock;
const PAGE_SIZE = 100;
const ROW_HEIGHT = 44;

type Open = { id: string; tab: ProductTab } | null;

function StockTab({
  onOpen,
  active,
  initialBelowMin,
}: {
  onOpen: (id: string) => void;
  active: boolean;
  initialBelowMin: boolean;
}) {
  const api = useApi();
  const canViewCost = useSession((s) => s.can('product.view_cost'));
  const [search, setSearch] = useState('');
  const q = useDebouncedValue(search.trim(), 250);
  const [categoryId, setCategoryId] = useState('');
  // `?below_min=1` (liên kết từ Tổng quan) mở sẵn lọc dưới mức tối thiểu.
  const [belowMin, setBelowMin] = useState(() => initialBelowMin);
  const [exporting, setExporting] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);

  const industries = useQuery({
    queryKey: ['industries'],
    queryFn: () => api.get<Industry[]>('/api/v1/industries'),
  });
  const categories = useQuery({
    queryKey: ['categories'],
    queryFn: () => api.get<Category[]>('/api/v1/categories'),
  });

  const filters = { q, category_id: categoryId, below_min_only: belowMin || undefined };
  const list = useInfiniteQuery({
    queryKey: ['stock', filters],
    queryFn: ({ pageParam }) =>
      api.get<StockPageDto>('/api/v1/stock', { ...filters, cursor: pageParam, limit: PAGE_SIZE }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (p) => p.next_cursor ?? undefined,
  });
  const rows = list.data?.pages.flatMap((p) => p.items) ?? [];

  // TanStack Virtual trả về hàm không memo được; component này không cần React Compiler.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 10,
  });
  const items = virtualizer.getVirtualItems();
  const lastIndex = items.length > 0 ? items[items.length - 1]!.index : -1;
  const { hasNextPage, isFetchingNextPage, isFetchNextPageError, fetchNextPage } = list;
  useEffect(() => {
    // Tải trang kế khi cuộn gần tới cuối.
    if (
      lastIndex >= rows.length - 10 &&
      hasNextPage &&
      !isFetchingNextPage &&
      !isFetchNextPageError
    )
      void fetchNextPage();
  }, [
    lastIndex,
    rows.length,
    hasNextPage,
    isFetchingNextPage,
    isFetchNextPageError,
    fetchNextPage,
  ]);

  // Quét mã vạch ở màn tồn kho: tìm đúng hàng đó.
  useBarcodeScanner((code) => setSearch(code), { enabled: active });

  async function exportExcel() {
    setExporting(true);
    try {
      const blob = await api.download('/api/v1/exports/products.xlsx');
      if (await saveDownload(blob, t.exportFileName)) toast.success(t.exported);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setExporting(false);
    }
  }

  const grid = `grid items-center gap-3 px-3 ${
    canViewCost ? 'grid-cols-[8rem_1fr_13rem_8rem_9rem_8rem]' : 'grid-cols-[8rem_1fr_13rem_8rem]'
  }`;
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <div className="flex flex-wrap items-center gap-3">
        <div className="relative w-96">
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
          aria-label={t.category}
          value={categoryId}
          onChange={(e) => setCategoryId(e.target.value)}
          className={`${inputCls} w-56`}
        >
          <option value="">{`${t.category}: ${vi.catalog.common.all}`}</option>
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
        <label className="flex cursor-pointer items-center gap-2">
          <input
            type="checkbox"
            checked={belowMin}
            onChange={(e) => setBelowMin(e.target.checked)}
          />
          {t.belowMinOnly}
        </label>
        <button
          type="button"
          onClick={() => void exportExcel()}
          disabled={exporting}
          className={`${btnSecondary} ml-auto inline-flex items-center gap-1`}
        >
          <Download size={14} />
          {t.exportExcel}
        </button>
      </div>

      <div className="flex min-h-0 flex-1 flex-col rounded-lg bg-white shadow-sm">
        <div
          className={`${grid} border-b border-slate-200 bg-slate-50 py-2 font-medium text-slate-600`}
        >
          <span>{t.sku}</span>
          <span>{t.name}</span>
          <span className="text-right">{t.qty}</span>
          {canViewCost && <span className="text-right">{t.unitCost}</span>}
          {canViewCost && <span className="text-right">{t.value}</span>}
          <span className="text-right">{t.minStock}</span>
        </div>
        <div ref={scrollRef} className="min-h-0 flex-1 overflow-auto">
          {list.isPending && <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>}
          {list.isError && !list.isFetchNextPageError && (
            <p className="p-4 text-red-600">{vi.catalog.common.loadFailed}</p>
          )}
          {list.isFetchNextPageError && (
            <div className="flex items-center gap-3 p-3 text-red-600">
              <span>{vi.catalog.common.loadMoreFailed}</span>
              <button type="button" className={btnSecondary} onClick={() => void fetchNextPage()}>
                {vi.common.retry}
              </button>
            </div>
          )}
          {!list.isPending && !list.isError && rows.length === 0 && (
            <p className="p-4 text-slate-500">{t.noResults}</p>
          )}
          <div style={{ height: virtualizer.getTotalSize(), position: 'relative' }}>
            {items.map((v) => {
              const r = rows[v.index]!;
              const units = unitsOf(r);
              return (
                <button
                  key={r.product_id}
                  type="button"
                  onClick={() => onOpen(r.product_id)}
                  className={`${grid} absolute left-0 w-full border-b border-slate-100 text-left hover:bg-blue-50`}
                  style={{ height: v.size, transform: `translateY(${v.start}px)` }}
                >
                  <span className="font-mono text-xs">{r.sku}</span>
                  <span className="truncate">{r.name}</span>
                  <span
                    className={`text-right ${
                      r.below_min || r.qty_milli < 0 ? 'font-medium text-amber-700' : ''
                    }`}
                    title={r.below_min ? t.belowMin : undefined}
                  >
                    {formatStockQty(r.qty_milli, units)}
                  </span>
                  {canViewCost && (
                    <span className="text-right">
                      {r.unit_cost == null ? '—' : formatVnd(r.unit_cost)}
                    </span>
                  )}
                  {canViewCost && (
                    <span className="text-right">{r.value == null ? '—' : formatVnd(r.value)}</span>
                  )}
                  <span className="text-right text-slate-500">
                    {r.min_stock_milli > 0 ? formatQty(r.min_stock_milli, r.base_unit) : '—'}
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      </div>
    </div>
  );
}

const expiryCls = {
  expired: 'bg-red-50 text-red-700',
  expiring: 'bg-amber-50 text-amber-800',
};

function ExpiryTab({ onOpen }: { onOpen: (id: string) => void }) {
  const api = useApi();
  const lots = useQuery({
    queryKey: ['stock', 'expiring'],
    queryFn: () => api.get<ExpiringLot[]>('/api/v1/stock/expiring', { include_expired: true }),
  });
  const rows = lots.data ?? [];
  const th = 'px-3 py-2 text-left font-medium text-slate-600';
  return (
    <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
      <table className="w-full border-collapse">
        <thead className="sticky top-0 bg-slate-50">
          <tr className="border-b border-slate-200">
            <th className={`${th} w-32`}>{t.sku}</th>
            <th className={th}>{t.name}</th>
            <th className={`${th} w-40`}>{t.expiry.lot}</th>
            <th className={`${th} w-32`}>{t.expiry.expiryDate}</th>
            <th className={`${th} w-28 text-right`}>{t.expiry.qty}</th>
            <th className={`${th} w-40`}>{t.expiry.status}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((l) => {
            const status = l.days_left < 0 ? 'expired' : 'expiring';
            return (
              <tr
                key={l.lot_id}
                data-status={status}
                tabIndex={0}
                onClick={() => onOpen(l.product_id)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') onOpen(l.product_id);
                }}
                className={`cursor-pointer border-b border-slate-100 focus:outline-none ${expiryCls[status]}`}
              >
                <td className="px-3 py-2 font-mono text-xs">{l.sku}</td>
                <td className="px-3 py-2">{l.name}</td>
                <td className="px-3 py-2">{l.lot_no || t.lots.noLotNo}</td>
                <td className="px-3 py-2">{formatDay(l.expiry_date)}</td>
                <td className="px-3 py-2 text-right">{formatStockQty(l.qty_milli, unitsOf(l))}</td>
                <td className="px-3 py-2 font-medium">{vi.daysLeft(l.days_left)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {lots.isPending && <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>}
      {lots.isError && <p className="p-4 text-red-600">{vi.catalog.common.loadFailed}</p>}
      {!lots.isPending && !lots.isError && rows.length === 0 && (
        <p className="p-4 text-slate-500">{t.expiry.empty}</p>
      )}
    </div>
  );
}

function StockContent() {
  const [params] = useSearchParams();
  // `?tab=expiry` mở sẵn thẻ Hạn dùng (liên kết từ Tổng quan).
  const [tab, setTab] = useState<'stock' | 'expiry'>(() =>
    params.get('tab') === 'expiry' ? 'expiry' : 'stock',
  );
  const [open, setOpen] = useState<Open>(null);
  const tabCls =
    'border-b-2 px-4 py-2 data-[state=active]:border-blue-600 data-[state=active]:font-medium data-[state=active]:text-blue-700 data-[state=inactive]:border-transparent';
  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <h1 className="text-lg font-semibold">{t.title}</h1>
      <Tabs.Root
        value={tab}
        onValueChange={(v) => setTab(v as 'stock' | 'expiry')}
        className="flex min-h-0 flex-1 flex-col"
      >
        <Tabs.List className="mb-3 flex border-b border-slate-200">
          <Tabs.Trigger value="stock" className={tabCls}>
            {t.tabStock}
          </Tabs.Trigger>
          <Tabs.Trigger value="expiry" className={tabCls}>
            {t.tabExpiry}
          </Tabs.Trigger>
        </Tabs.List>
        <Tabs.Content value="stock" className="flex min-h-0 flex-1 flex-col">
          <StockTab
            active={tab === 'stock' && open === null}
            initialBelowMin={params.get('below_min') === '1'}
            onOpen={(id) => setOpen({ id, tab: 'lots' })}
          />
        </Tabs.Content>
        <Tabs.Content value="expiry" className="flex min-h-0 flex-1 flex-col">
          <ExpiryTab onOpen={(id) => setOpen({ id, tab: 'lots' })} />
        </Tabs.Content>
      </Tabs.Root>
      {open && (
        <ProductForm
          key={open.id}
          productId={open.id}
          initialTab={open.tab}
          onClose={() => setOpen(null)}
          onOpenProduct={(id) => setOpen({ id, tab: 'info' })}
        />
      )}
    </div>
  );
}

export function StockPage() {
  return (
    <RequirePermission perm="product.view">
      <StockContent />
    </RequirePermission>
  );
}
