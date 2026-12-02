// Tab Hàng bán chạy (`report.sales`): theo hàng / danh mục, sắp theo số lượng / doanh thu /
// lợi nhuận (chỉ khi có `report.profit`), top 50 kèm biểu đồ top 10.
import { HBarChart } from '@/components/charts/HBarChart';
import { inlineInputCls } from '@/components/styles';
import { formatQty, formatStockQty, formatVnd, formatVndShort } from '@/lib/format';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { ExportButton } from './ExportButton';
import { formatBp } from './reportModel';
import type { ProductRow, ProductsReport } from './reportModel';
import { salesFilters, useReport } from './reportQuery';
import type { ReportCtx } from './reportQuery';
import { negCls, td, tdName, tdr, th, thr } from './reportStyles';
import { QueryFallback, QueryStatus, SalesFilterBar, SearchBox, Section } from './reportUi';

const t = vi.reports.products;
const TOP = 50;
const CHART_TOP = 10;

type Sort = 'qty' | 'revenue' | 'profit';

/** Số lượng theo đơn vị của hàng (`1 thùng 2 lon`); theo danh mục thì cộng đơn vị cơ bản. */
function qty(r: ProductRow, milli: number): string {
  if (r.display_units.length > 0) return formatStockQty(milli, r.display_units);
  return formatQty(milli, r.base_unit ?? '').trim();
}

export function ProductsTab({ ctx }: { ctx: ReportCtx }) {
  const canProfit = useSession((s) => s.can('report.profit'));
  const by = ctx.param('by') === 'category' ? 'category' : 'product';
  const rawSort = ctx.param('sort');
  const sort: Sort =
    rawSort === 'qty' || (rawSort === 'profit' && canProfit) ? (rawSort as Sort) : 'revenue';
  const search = ctx.param('q');
  const base = {
    from: ctx.from,
    to: ctx.to,
    group: by,
    sort,
    ...(search ? { q: search } : {}),
    ...salesFilters(ctx),
  };
  const q = useReport<ProductsReport>('products', 'products', { ...base, limit: TOP });
  const r = q.data;
  const rows = r?.rows ?? [];
  const chartRows = rows.slice(0, CHART_TOP);
  const metric = (row: ProductRow) =>
    sort === 'qty' ? row.net_milli : sort === 'profit' ? (row.profit ?? 0) : row.net;
  const cols = canProfit ? 11 : 8;

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <SalesFilterBar ctx={ctx} />
        <ExportButton path="products.xlsx" query={{ ...base, limit: 0 }} fileKind="hang-ban-chay" />
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <select
          aria-label={t.by}
          value={by}
          onChange={(e) =>
            ctx.set({ by: e.target.value === 'category' ? 'category' : null, q: null })
          }
          className={`${inlineInputCls} w-40`}
        >
          <option value="product">{t.byProduct}</option>
          <option value="category">{t.byCategory}</option>
        </select>
        <select
          aria-label={t.sort}
          value={sort}
          onChange={(e) => ctx.set({ sort: e.target.value === 'revenue' ? null : e.target.value })}
          className={`${inlineInputCls} w-40`}
        >
          <option value="qty">{t.sorts.qty}</option>
          <option value="revenue">{t.sorts.revenue}</option>
          {canProfit && <option value="profit">{t.sorts.profit}</option>}
        </select>
        <SearchBox
          key={by}
          value={search}
          onCommit={(v) => ctx.set({ q: v })}
          placeholder={by === 'category' ? t.searchCategory : t.searchProduct}
        />
        {r && <span className="text-slate-500">{t.shown(rows.length, r.total_rows)}</span>}
      </div>
      <QueryStatus q={q} />
      <QueryFallback q={q} />
      {r && (
        <>
          {chartRows.length > 0 && (
            <Section title={`${t.sorts[sort]} · top ${chartRows.length}`}>
              <HBarChart
                data={chartRows.map((row) => ({ label: row.name, value: metric(row) }))}
                format={(n, i) => (sort === 'qty' ? qty(chartRows[i]!, n) : formatVndShort(n))}
                ariaLabel={t.chartAria}
              />
            </Section>
          )}
          <div className="overflow-x-auto rounded border border-slate-200 bg-white">
            <table className="w-full border-collapse">
              <thead className="bg-slate-50">
                <tr>
                  <th className={thr}>{t.rank}</th>
                  <th className={th}>{by === 'category' ? t.category : t.name}</th>
                  <th className={thr}>{t.sold}</th>
                  <th className={thr}>{t.returned}</th>
                  <th className={thr}>{t.netQty}</th>
                  <th className={thr}>{t.sales}</th>
                  <th className={thr}>{t.returns}</th>
                  <th className={thr}>{t.net}</th>
                  {canProfit && <th className={thr}>{t.cogs}</th>}
                  {canProfit && <th className={thr}>{t.profit}</th>}
                  {canProfit && <th className={thr}>{t.margin}</th>}
                </tr>
              </thead>
              <tbody>
                {rows.map((row, i) => (
                  <tr key={row.id ?? `-${i}`} className="border-t border-slate-100">
                    <td className={`${tdr} text-slate-400`}>{i + 1}</td>
                    <td className={tdName}>
                      {row.name}
                      {row.sku && <span className="ml-1 text-xs text-slate-400">{row.sku}</span>}
                    </td>
                    <td className={tdr}>{qty(row, row.sold_milli)}</td>
                    <td className={tdr}>
                      {row.returned_milli ? qty(row, row.returned_milli) : ''}
                    </td>
                    <td className={`${tdr} font-medium`}>{qty(row, row.net_milli)}</td>
                    <td className={tdr}>{formatVnd(row.sales)}</td>
                    <td className={tdr}>{row.returns ? formatVnd(row.returns) : ''}</td>
                    <td className={`${tdr} ${negCls(row.net)}`}>{formatVnd(row.net)}</td>
                    {canProfit && (
                      <td className={tdr}>{row.cogs == null ? '—' : formatVnd(row.cogs)}</td>
                    )}
                    {canProfit && (
                      <td className={`${tdr} ${negCls(row.profit ?? 0)}`}>
                        {row.profit == null ? '—' : formatVnd(row.profit)}
                      </td>
                    )}
                    {canProfit && (
                      <td className={tdr}>
                        {row.margin_bp == null ? '—' : formatBp(row.margin_bp)}
                      </td>
                    )}
                  </tr>
                ))}
                {rows.length === 0 && (
                  <tr>
                    <td colSpan={cols} className={`${td} text-slate-500`}>
                      {vi.reports.empty}
                    </td>
                  </tr>
                )}
                <tr className="border-t border-slate-300 font-medium" title={t.totalsHint}>
                  <td className={td} />
                  <td className={td}>{vi.reports.total}</td>
                  <td className={td} colSpan={3} />
                  <td className={tdr}>{formatVnd(r.totals.sales)}</td>
                  <td className={tdr}>{formatVnd(r.totals.returns)}</td>
                  <td className={`${tdr} ${negCls(r.totals.net)}`}>{formatVnd(r.totals.net)}</td>
                  {canProfit && (
                    <td className={tdr}>
                      {r.totals.cogs == null ? '—' : formatVnd(r.totals.cogs)}
                    </td>
                  )}
                  {canProfit && (
                    <td className={tdr}>
                      {r.totals.profit == null ? '—' : formatVnd(r.totals.profit)}
                    </td>
                  )}
                  {canProfit && <td className={td} />}
                </tr>
              </tbody>
            </table>
          </div>
          <p className="text-xs text-slate-500">{t.totalsHint}</p>
        </>
      )}
    </div>
  );
}
