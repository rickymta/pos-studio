// Tab Lợi nhuận (`report.profit`): cùng truy vấn `/reports/sales` với tab Doanh thu (một
// request), biểu đồ thuần + lợi nhuận, bảng theo kỳ và lợi nhuận theo danh mục.
import { BarChart } from '@/components/charts/BarChart';
import { formatVnd, formatVndShort } from '@/lib/format';
import { vi } from '@/locales/vi';
import { ExportButton } from './ExportButton';
import { formatBp, marginPct, salesSeries } from './reportModel';
import type { ProductsReport, SalesReport, SalesTotals } from './reportModel';
import { salesFilters, salesParams, useReport } from './reportQuery';
import type { ReportCtx } from './reportQuery';
import { negCls, td, tdr, th, thr } from './reportStyles';
import { QueryFallback, QueryStatus, SalesFilterBar, Section, Stat } from './reportUi';

const t = vi.reports.profit;

function ProfitCells({ s }: { s: SalesTotals }) {
  const margin = s.profit == null ? null : marginPct(s.profit, s.net);
  return (
    <>
      <td className={`${tdr} ${negCls(s.net)}`}>{formatVnd(s.net)}</td>
      <td className={tdr}>{s.cogs == null ? '—' : formatVnd(s.cogs)}</td>
      <td className={`${tdr} ${negCls(s.profit ?? 0)}`}>
        {s.profit == null ? '—' : formatVnd(s.profit)}
      </td>
      <td className={tdr}>{margin ?? '—'}</td>
    </>
  );
}

function ByCategory({ ctx }: { ctx: ReportCtx }) {
  const params = {
    from: ctx.from,
    to: ctx.to,
    group: 'category',
    sort: 'profit',
    limit: 500,
    ...salesFilters(ctx),
  };
  const q = useReport<ProductsReport>('products', 'products', params);
  return (
    <Section title={t.byCategory}>
      <QueryFallback q={q} />
      {q.data && (
        <div className="max-h-96 overflow-auto">
          <table className="w-full border-collapse">
            <thead className="sticky top-0 bg-slate-50">
              <tr>
                <th className={th}>{t.category}</th>
                <th className={thr}>{t.net}</th>
                <th className={thr}>{t.cogs}</th>
                <th className={thr}>{t.profit}</th>
                <th className={thr}>{t.margin}</th>
              </tr>
            </thead>
            <tbody>
              {q.data.rows.map((r) => (
                <tr key={r.id ?? '-'} className="border-t border-slate-100">
                  <td className={td}>{r.name}</td>
                  <td className={`${tdr} ${negCls(r.net)}`}>{formatVnd(r.net)}</td>
                  <td className={tdr}>{r.cogs == null ? '—' : formatVnd(r.cogs)}</td>
                  <td className={`${tdr} ${negCls(r.profit ?? 0)}`}>
                    {r.profit == null ? '—' : formatVnd(r.profit)}
                  </td>
                  <td className={tdr}>{r.margin_bp == null ? '—' : formatBp(r.margin_bp)}</td>
                </tr>
              ))}
              {q.data.rows.length === 0 && (
                <tr>
                  <td colSpan={5} className={`${td} text-slate-500`}>
                    {vi.reports.empty}
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      )}
    </Section>
  );
}

export function ProfitTab({ ctx }: { ctx: ReportCtx }) {
  const params = salesParams(ctx);
  const q = useReport<SalesReport>('sales', 'sales', params);
  const r = q.data;
  const s = r?.totals;
  const margin = s?.profit == null ? null : marginPct(s.profit, s.net);
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <SalesFilterBar ctx={ctx} />
        <ExportButton path="sales.xlsx" query={params} fileKind="doanh-thu" />
      </div>
      <QueryStatus q={q} />
      <QueryFallback q={q} />
      {r && s && (
        <>
          <div className="grid grid-cols-2 gap-2 md:grid-cols-4">
            <Stat label={t.net} value={formatVnd(s.net)} cls={negCls(s.net)} />
            <Stat label={t.cogs} value={s.cogs == null ? '—' : formatVnd(s.cogs)} />
            <Stat
              label={t.profit}
              value={s.profit == null ? '—' : formatVnd(s.profit)}
              cls={negCls(s.profit ?? 0) || 'text-emerald-700'}
            />
            <Stat label={t.margin} value={margin ?? '—'} />
          </div>
          <Section title={vi.reports.sales.byPeriod}>
            <BarChart
              data={salesSeries(r.series, true)}
              format={formatVndShort}
              ariaLabel={t.chartAria}
              valueName={t.net}
              value2Name={t.profit}
              height={220}
            />
            <div className="max-h-96 overflow-auto">
              <table className="w-full border-collapse">
                <thead className="sticky top-0 bg-slate-50">
                  <tr>
                    <th className={th}>{vi.reports.sales.period}</th>
                    <th className={thr}>{t.net}</th>
                    <th className={thr}>{t.cogs}</th>
                    <th className={thr}>{t.profit}</th>
                    <th className={thr}>{t.margin}</th>
                  </tr>
                </thead>
                <tbody>
                  {r.series.map((p) => (
                    <tr key={p.period.key} className="border-t border-slate-100">
                      <td className={td}>{p.period.label}</td>
                      <ProfitCells s={p.totals} />
                    </tr>
                  ))}
                  <tr className="border-t border-slate-300 font-medium">
                    <td className={td}>{vi.reports.total}</td>
                    <ProfitCells s={s} />
                  </tr>
                </tbody>
              </table>
            </div>
          </Section>
          <ByCategory ctx={ctx} />
        </>
      )}
    </div>
  );
}
