import { useInfiniteQuery, useQuery } from '@tanstack/react-query';
import { useVirtualizer } from '@tanstack/react-virtual';
import { ImageOff, Plus, Search } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { RequirePermission } from '@/app/RequirePermission';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { useBarcodeScanner } from '@/hooks/useBarcodeScanner';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { ApiError, errorMessage } from '@/lib/api/errors';
import { imageUrl, useApi, useBaseUrl } from '@/lib/api/hooks';
import { formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { flattenCategories } from './categoryTree';
import { ProductForm } from './ProductForm';
import type { BarcodeHit, Category, Industry, ProductPage } from './productModel';

const t = vi.catalog.products;
const PAGE_SIZE = 50;
const ROW_HEIGHT = 56;
const GRID = 'grid grid-cols-[3.5rem_9rem_1fr_8rem_9rem] items-center gap-3 px-3';

type FormState = { id?: string; barcode?: string } | null;
type Status = 'all' | 'active' | 'inactive';

function ProductListContent() {
  const api = useApi();
  const baseUrl = useBaseUrl();
  const canEdit = useSession((s) => s.can('product.edit'));
  const [search, setSearch] = useState('');
  const q = useDebouncedValue(search.trim(), 250);
  const [industryId, setIndustryId] = useState('');
  const [categoryId, setCategoryId] = useState('');
  const [status, setStatus] = useState<Status>('all');
  const [form, setForm] = useState<FormState>(null);
  const scrollRef = useRef<HTMLDivElement>(null);

  const industries = useQuery({
    queryKey: ['industries'],
    queryFn: () => api.get<Industry[]>('/api/v1/industries'),
  });
  const categories = useQuery({
    queryKey: ['categories'],
    queryFn: () => api.get<Category[]>('/api/v1/categories'),
  });
  const categoryOptions = flattenCategories(
    (categories.data ?? []).filter((c) => c.industry_id === industryId),
  );

  const filters = {
    q,
    industry_id: industryId,
    category_id: categoryId,
    active: status === 'all' ? undefined : status === 'active',
  };
  const list = useInfiniteQuery({
    queryKey: ['products', filters],
    queryFn: ({ pageParam }) =>
      api.get<ProductPage>('/api/v1/products', { ...filters, cursor: pageParam, limit: PAGE_SIZE }),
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
    overscan: 8,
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

  useBarcodeScanner(
    (code) => {
      void (async () => {
        try {
          const hit = await api.get<BarcodeHit>(`/api/v1/barcodes/${encodeURIComponent(code)}`);
          setForm({ id: hit.product_id });
        } catch (e) {
          if (e instanceof ApiError && e.code === 'NOT_FOUND') {
            if (canEdit) setForm({ barcode: code });
            else toast.error(`${t.noResults}: ${code}`);
          } else toast.error(errorMessage(e) || t.scanLookupFailed);
        }
      })();
    },
    { enabled: form === null },
  );

  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="mr-auto text-lg font-semibold">{t.title}</h1>
        {canEdit && (
          <button
            type="button"
            onClick={() => setForm({})}
            className={`${btnPrimary} inline-flex items-center gap-1`}
          >
            <Plus size={14} />
            {t.add}
          </button>
        )}
      </div>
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
          aria-label={t.industry}
          value={industryId}
          onChange={(e) => {
            setIndustryId(e.target.value);
            setCategoryId('');
          }}
          className={`${inputCls} w-48`}
        >
          <option value="">{`${t.industry}: ${vi.catalog.common.all}`}</option>
          {(industries.data ?? []).map((i) => (
            <option key={i.id} value={i.id}>
              {i.name}
            </option>
          ))}
        </select>
        <select
          aria-label={t.category}
          value={categoryId}
          disabled={industryId === ''}
          onChange={(e) => setCategoryId(e.target.value)}
          className={`${inputCls} w-48`}
        >
          <option value="">{`${t.category}: ${vi.catalog.common.all}`}</option>
          {categoryOptions.map(({ category, depth }) => (
            <option key={category.id} value={category.id}>
              {`${'— '.repeat(depth)}${category.name}`}
            </option>
          ))}
        </select>
        <select
          aria-label={t.status}
          value={status}
          onChange={(e) => setStatus(e.target.value as Status)}
          className={`${inputCls} w-44`}
        >
          <option value="all">{`${t.status}: ${vi.catalog.common.all}`}</option>
          <option value="active">{t.statusActive}</option>
          <option value="inactive">{t.statusInactive}</option>
        </select>
      </div>

      <div className="flex min-h-0 flex-1 flex-col rounded-lg bg-white shadow-sm">
        <div
          className={`${GRID} border-b border-slate-200 bg-slate-50 py-2 font-medium text-slate-600`}
        >
          <span />
          <span>{t.sku}</span>
          <span>{t.name}</span>
          <span>{t.saleUnit}</span>
          <span className="text-right">{t.price}</span>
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
              const p = rows[v.index]!;
              return (
                <button
                  key={p.id}
                  type="button"
                  onClick={() => setForm({ id: p.id })}
                  className={`${GRID} absolute left-0 w-full border-b border-slate-100 text-left hover:bg-blue-50 ${
                    p.active ? '' : 'text-slate-400'
                  }`}
                  style={{ height: v.size, transform: `translateY(${v.start}px)` }}
                >
                  {p.primary_image_id ? (
                    <img
                      src={imageUrl(baseUrl, p.primary_image_id, 'thumb')}
                      alt=""
                      loading="lazy"
                      className="h-10 w-10 rounded border border-slate-200 object-cover"
                    />
                  ) : (
                    <span className="flex h-10 w-10 items-center justify-center rounded border border-slate-200 bg-slate-50 text-slate-300">
                      <ImageOff size={16} aria-label={t.noImage} />
                    </span>
                  )}
                  <span className="font-mono text-xs">{p.sku}</span>
                  <span className="truncate">
                    {p.name}
                    {!p.active && ` (${t.statusInactive})`}
                  </span>
                  <span>{p.default_sale_unit_name}</span>
                  <span className="text-right">{formatVnd(p.default_sale_price)}</span>
                </button>
              );
            })}
          </div>
        </div>
      </div>

      {form && (
        <ProductForm
          key={form.id ?? `new:${form.barcode ?? ''}`}
          productId={form.id}
          initialBarcode={form.barcode}
          onClose={() => setForm(null)}
          onOpenProduct={(id) => setForm({ id })}
        />
      )}
    </div>
  );
}

export function ProductListPage() {
  return (
    <RequirePermission perm="product.view">
      <ProductListContent />
    </RequirePermission>
  );
}
