import { useInfiniteQuery } from '@tanstack/react-query';
import { useVirtualizer } from '@tanstack/react-virtual';
import { Search, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { btnSecondary, inputCls } from '@/components/styles';
import { useBarcodeScanner } from '@/hooks/useBarcodeScanner';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { useApi } from '@/lib/api/hooks';
import { formatDateTime, formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { todayLocal } from './returnModel';
import type { InvoicePage, InvoiceStatus } from './returnModel';

const t = vi.sales.invoiceList;
const PAGE_SIZE = 100;
const ROW_HEIGHT = 40;
const STATUSES: InvoiceStatus[] = ['completed', 'cancelled'];

const badgeCls: Record<string, string> = {
  completed: 'bg-emerald-50 text-emerald-700',
  cancelled: 'bg-slate-100 text-slate-500',
};

/** Nhãn trạng thái hoá đơn / phiếu trả hàng bán (cùng hai giá trị `completed` / `cancelled`). */
export function SaleStatusBadge({ status }: { status: string }) {
  return (
    <span className={`rounded px-2 py-0.5 text-xs font-medium ${badgeCls[status] ?? ''}`}>
      {(vi.sales.status as Record<string, string>)[status] ?? status}
    </span>
  );
}

const grid =
  'grid grid-cols-[8rem_9rem_minmax(10rem,1fr)_9rem_7rem_8rem_7rem] items-center gap-3 px-3';

function InvoiceListContent() {
  const api = useApi();
  const [params, setParams] = useSearchParams();
  const shiftId = params.get('shift_id') ?? '';
  const [search, setSearch] = useState('');
  const q = useDebouncedValue(search.trim(), 250);
  const [status, setStatus] = useState<InvoiceStatus | ''>('');
  const [from, setFrom] = useState(todayLocal);
  const [to, setTo] = useState(todayLocal);
  const scrollRef = useRef<HTMLDivElement>(null);

  // Tìm theo mã / SĐT thì tìm mọi ngày (hoá đơn khách mang tới thường không phải hôm nay).
  const byDate = q === '' && shiftId === '';
  const filters = {
    q,
    status,
    shift_id: shiftId,
    from: byDate ? from : '',
    to: byDate ? to : '',
  };
  const list = useInfiniteQuery({
    queryKey: ['invoices', filters],
    queryFn: ({ pageParam }) =>
      api.get<InvoicePage>('/api/v1/invoices', { ...filters, cursor: pageParam, limit: PAGE_SIZE }),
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

  // Quét mã vạch HD in trên hoá đơn: tìm đúng hoá đơn đó.
  useBarcodeScanner((code) => setSearch(code));

  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <h1 className="text-lg font-semibold">{t.title}</h1>
      <div className="flex flex-wrap items-center gap-3">
        <div className="relative w-72">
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
          onChange={(e) => setStatus(e.target.value as InvoiceStatus | '')}
          className={`${inputCls} w-48`}
        >
          <option value="">{`${t.status}: ${vi.catalog.common.all}`}</option>
          {STATUSES.map((s) => (
            <option key={s} value={s}>
              {vi.sales.status[s]}
            </option>
          ))}
        </select>
        <label className="flex items-center gap-2">
          <span className="text-slate-600">{t.from}</span>
          <input
            type="date"
            value={from}
            max={to || undefined}
            disabled={!byDate}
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
            disabled={!byDate}
            onChange={(e) => setTo(e.target.value)}
            className={`${inputCls} w-40`}
          />
        </label>
        {shiftId && (
          <span className="inline-flex items-center gap-1 rounded bg-blue-50 px-2 py-1 text-blue-800">
            {t.shiftFilter}
            <button
              type="button"
              aria-label={t.clearShift}
              title={t.clearShift}
              onClick={() => {
                params.delete('shift_id');
                setParams(params, { replace: true });
              }}
              className="rounded p-0.5 hover:bg-blue-100"
            >
              <X size={12} />
            </button>
          </span>
        )}
      </div>

      <div className="flex min-h-0 flex-1 flex-col overflow-x-auto rounded-lg bg-white shadow-sm">
        <div className="flex min-h-0 min-w-[56rem] flex-1 flex-col">
          <div
            className={`${grid} border-b border-slate-200 bg-slate-50 py-2 font-medium text-slate-600`}
          >
            <span>{t.code}</span>
            <span>{t.createdAt}</span>
            <span>{t.customer}</span>
            <span>{t.cashier}</span>
            <span>{t.status}</span>
            <span className="text-right">{t.total}</span>
            <span className="text-right">{t.debt}</span>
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
                return (
                  <Link
                    key={r.id}
                    to={`/invoices/${r.id}`}
                    className={`${grid} absolute left-0 w-full border-b border-slate-100 hover:bg-blue-50 focus:bg-blue-50 focus:outline-none ${
                      r.status === 'cancelled' ? 'text-slate-400' : ''
                    }`}
                    style={{ height: v.size, transform: `translateY(${v.start}px)` }}
                  >
                    <span className="font-mono text-xs">{r.code}</span>
                    <span>{formatDateTime(r.created_at)}</span>
                    <span className="truncate">{r.customer_name ?? vi.sales.walkIn}</span>
                    <span className="truncate">{r.cashier_name ?? ''}</span>
                    <span>
                      <SaleStatusBadge status={r.status} />
                    </span>
                    <span className="text-right font-medium">{formatVnd(r.total)}</span>
                    <span className="text-right text-amber-700">
                      {r.debt_amount > 0 ? formatVnd(r.debt_amount) : ''}
                    </span>
                  </Link>
                );
              })}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

/** Xem hoá đơn cần `sale.sell` hoặc `sale.return` (khớp quyền đọc ở máy chính). */
export function InvoiceListPage() {
  return (
    <RequirePermission perm={['sale.sell', 'sale.return']}>
      <InvoiceListContent />
    </RequirePermission>
  );
}
