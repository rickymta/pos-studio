// Tab Xuất nhập tồn (`product.view`): bảng phân trang theo mã hàng, dòng tổng (mọi hàng theo bộ
// lọc), giá trị theo giá vốn chỉ khi DTO có (`product.view_cost`).
import { keepPreviousData, useInfiniteQuery } from '@tanstack/react-query';
import { Link } from 'react-router';
import { btnSecondary } from '@/components/styles';
import { useApi } from '@/lib/api/hooks';
import { formatQty, formatStockQty, formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { ExportButton } from './ExportButton';
import type { MovementReport, MovementRow, Qv } from './reportModel';
import { compact } from './reportQuery';
import type { ReportCtx } from './reportQuery';
import { td, tdName, tdr, th, thr } from './reportStyles';
import { CategorySelect, QueryFallback, QueryStatus, SearchBox } from './reportUi';

const t = vi.reports.movement;
const PAGE_SIZE = 100;

const KINDS = [
  ['opening', t.opening],
  ['purchase', t.purchase],
  ['purchase_return', t.purchaseReturn],
  ['sale', t.sale],
  ['sale_return', t.saleReturn],
  ['adjust', t.adjust],
  ['closing', t.closing],
] as const;

type Kind = (typeof KINDS)[number][0];

function QvCell({
  v,
  fmt,
  strong = false,
}: {
  v: Qv;
  fmt: (milli: number) => string;
  strong?: boolean;
}) {
  return (
    <td
      className={`${tdr} ${strong ? 'font-medium' : ''} ${v.qty_milli < 0 ? 'text-red-600' : ''}`}
    >
      <div>{v.qty_milli === 0 && !strong ? '' : fmt(v.qty_milli)}</div>
      {v.value != null && (v.value !== 0 || strong) && (
        <div className="text-xs text-slate-500">{formatVnd(v.value)}</div>
      )}
    </td>
  );
}

export function MovementTab({ ctx }: { ctx: ReportCtx }) {
  const api = useApi();
  const search = ctx.param('q');
  const categoryId = ctx.param('category_id');
  // Mặc định chỉ hàng có phát sinh (`only_active=0` trên URL để xem mọi hàng).
  const onlyActive = ctx.param('only_active') !== '0';
  const params = compact({
    from: ctx.from,
    to: ctx.to,
    q: search,
    category_id: categoryId,
    only_active: onlyActive,
  });
  const q = useInfiniteQuery({
    queryKey: ['report', 'stock-movement', params],
    queryFn: ({ pageParam }) =>
      api.get<MovementReport>('/api/v1/reports/stock-movement', {
        ...params,
        cursor: pageParam,
        limit: PAGE_SIZE,
      }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (p) => p.next_cursor ?? undefined,
    placeholderData: keepPreviousData,
    staleTime: Infinity,
    refetchOnWindowFocus: false,
  });
  const pages = q.data?.pages ?? [];
  const rows: MovementRow[] = pages.flatMap((p) => p.items);
  const totals = pages[0]?.totals;
  // Có giá trị khi DTO có (`product.view_cost`); không đoán theo quyền ở giao diện.
  const hasValue = totals ? totals.opening.value != null : false;
  const hasCostAdjust = totals ? totals.cost_adjust != null : false;
  const totalQty = (m: number) => formatQty(m, '').trim();

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <SearchBox value={search} onCommit={(v) => ctx.set({ q: v })} placeholder={t.search} />
          <CategorySelect value={categoryId} onChange={(v) => ctx.set({ category_id: v })} />
          <label className="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={onlyActive}
              onChange={(e) => ctx.set({ only_active: e.target.checked ? null : '0' })}
            />
            {t.onlyActive}
          </label>
          <Link to="/stock?below_min=1" className="text-blue-700 hover:underline">
            {t.lowStock}
          </Link>
          <Link to="/stock?tab=expiry" className="text-blue-700 hover:underline">
            {t.expiry}
          </Link>
        </div>
        <ExportButton path="stock-movement.xlsx" query={params} fileKind="xuat-nhap-ton" />
      </div>
      <QueryStatus q={q} />
      <QueryFallback q={q} />
      {totals && (
        <>
          <div className="overflow-x-auto rounded border border-slate-200 bg-white">
            <table className="w-full border-collapse">
              <thead className="bg-slate-50">
                <tr>
                  <th className={th}>{t.sku}</th>
                  <th className={th}>{t.name}</th>
                  {KINDS.map(([k, label]) => (
                    <th key={k} className={thr}>
                      {label}
                    </th>
                  ))}
                  {hasCostAdjust && <th className={thr}>{t.costAdjust}</th>}
                </tr>
              </thead>
              <tbody>
                <tr
                  className="border-b border-slate-300 bg-slate-50/50 font-medium"
                  data-testid="movement-total"
                >
                  <td className={td} />
                  <td className={td}>{vi.reports.total}</td>
                  {KINDS.map(([k]) => (
                    <QvCell key={k} v={totals[k as Kind]} fmt={totalQty} strong />
                  ))}
                  {hasCostAdjust && <td className={tdr}>{formatVnd(totals.cost_adjust ?? 0)}</td>}
                </tr>
                {rows.map((r) => {
                  const fmt = (m: number) => formatStockQty(m, r.display_units);
                  return (
                    <tr key={r.product_id} className="border-t border-slate-100 align-top">
                      <td className={`${td} font-mono text-xs`}>{r.sku}</td>
                      <td className={tdName}>{r.name}</td>
                      {KINDS.map(([k]) => (
                        <QvCell
                          key={k}
                          v={r[k as Kind]}
                          fmt={fmt}
                          strong={k === 'opening' || k === 'closing'}
                        />
                      ))}
                      {hasCostAdjust && (
                        <td className={tdr}>{r.cost_adjust ? formatVnd(r.cost_adjust) : ''}</td>
                      )}
                    </tr>
                  );
                })}
                {rows.length === 0 && (
                  <tr>
                    <td colSpan={KINDS.length + 3} className={`${td} text-slate-500`}>
                      {vi.reports.empty}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
          <p className="text-xs text-slate-500">
            {t.totalsHint}
            {hasValue && ` ${t.valueHint}`}
          </p>
          {q.hasNextPage && (
            <div>
              <button
                type="button"
                className={btnSecondary}
                disabled={q.isFetchingNextPage}
                onClick={() => void q.fetchNextPage()}
              >
                {t.loadMore}
              </button>
            </div>
          )}
        </>
      )}
    </div>
  );
}
