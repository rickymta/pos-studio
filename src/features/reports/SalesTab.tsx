// Tab Doanh thu (`report.sales`): thẻ tổng, biểu đồ theo kỳ, bảng theo kỳ, phương thức thanh
// toán (không có khi lọc danh mục), theo thu ngân, theo quầy.
import { BarChart } from '@/components/charts/BarChart';
import { formatVnd, formatVndShort } from '@/lib/format';
import { vi } from '@/locales/vi';
import { ExportButton } from './ExportButton';
import { avgPerInvoice, salesSeries } from './reportModel';
import type { PartyRow, SalesReport } from './reportModel';
import { salesParams, useReport } from './reportQuery';
import type { ReportCtx } from './reportQuery';
import { negCls, td, tdr, th, thr } from './reportStyles';
import { QueryFallback, QueryStatus, SalesFilterBar, Section, Stat } from './reportUi';

const t = vi.reports.sales;

function PartyTable({ title, rows }: { title: string; rows: PartyRow[] }) {
  return (
    <Section title={title}>
      <div className="overflow-x-auto">
        <table className="w-full border-collapse">
          <thead className="bg-slate-50">
            <tr>
              <th className={th}>{t.name}</th>
              <th className={thr}>{t.invoiceCount}</th>
              <th className={thr}>{t.sales}</th>
              <th className={thr}>{t.returns}</th>
              <th className={thr}>{t.net}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.id ?? '-'} className="border-t border-slate-100">
                <td className={td}>{r.id ? r.name : vi.reports.unknown}</td>
                <td className={tdr}>{r.totals.invoice_count}</td>
                <td className={tdr}>{formatVnd(r.totals.sales)}</td>
                <td className={tdr}>{formatVnd(r.totals.returns)}</td>
                <td className={`${tdr} ${negCls(r.totals.net)}`}>{formatVnd(r.totals.net)}</td>
              </tr>
            ))}
            {rows.length === 0 && (
              <tr>
                <td colSpan={5} className={`${td} text-slate-500`}>
                  {vi.reports.empty}
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </Section>
  );
}

function Payments({ r }: { r: SalesReport }) {
  const p = r.payments;
  if (!p) {
    return (
      <Section title={t.payments}>
        <p className="text-slate-500">{t.paymentsHidden}</p>
      </Section>
    );
  }
  const rows: [string, number, number][] = [
    [t.cash, p.cash, p.refund_cash],
    [t.transfer, p.transfer, p.refund_transfer],
    [t.debt, p.debt, p.refund_debt],
  ];
  return (
    <Section title={t.payments}>
      <table className="w-full border-collapse">
        <thead className="bg-slate-50">
          <tr>
            <th className={th} />
            <th className={thr}>{t.receipts}</th>
            <th className={thr}>{t.refunds}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(([label, a, b]) => (
            <tr key={label} className="border-t border-slate-100">
              <td className={td}>{label}</td>
              <td className={tdr}>{formatVnd(a)}</td>
              <td className={tdr}>{formatVnd(b)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Section>
  );
}

export function SalesTab({ ctx }: { ctx: ReportCtx }) {
  const params = salesParams(ctx);
  const q = useReport<SalesReport>('sales', 'sales', params);
  const r = q.data;
  const s = r?.totals;
  const avg = s ? avgPerInvoice(s) : null;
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
          <div className="grid grid-cols-2 gap-2 md:grid-cols-4 xl:grid-cols-7">
            <Stat label={t.gross} value={formatVnd(s.gross)} />
            <Stat label={t.discount} value={formatVnd(s.discount)} />
            <Stat label={t.sales} value={formatVnd(s.sales)} />
            <Stat
              label={t.returns}
              value={formatVnd(s.returns)}
              sub={t.returnCount(s.return_count)}
            />
            <Stat label={t.net} value={formatVnd(s.net)} cls={negCls(s.net) || 'text-blue-700'} />
            <Stat label={t.invoiceCount} value={String(s.invoice_count)} />
            <Stat label={t.avg} value={avg === null ? '—' : formatVnd(avg)} />
          </div>
          <Section title={t.byPeriod}>
            <BarChart
              data={salesSeries(r.series)}
              format={formatVndShort}
              ariaLabel={t.chartAria}
              valueName={t.net}
              height={220}
            />
            <div className="max-h-96 overflow-auto">
              <table className="w-full border-collapse">
                <thead className="sticky top-0 bg-slate-50">
                  <tr>
                    <th className={th}>{t.period}</th>
                    <th className={thr}>{t.invoiceCount}</th>
                    <th className={thr}>{t.gross}</th>
                    <th className={thr}>{t.discount}</th>
                    <th className={thr}>{t.sales}</th>
                    <th className={thr}>{t.returns}</th>
                    <th className={thr}>{t.net}</th>
                  </tr>
                </thead>
                <tbody>
                  {r.series.map((p) => (
                    <tr key={p.period.key} className="border-t border-slate-100">
                      <td className={td}>{p.period.label}</td>
                      <td className={tdr}>{p.totals.invoice_count}</td>
                      <td className={tdr}>{formatVnd(p.totals.gross)}</td>
                      <td className={tdr}>{formatVnd(p.totals.discount)}</td>
                      <td className={tdr}>{formatVnd(p.totals.sales)}</td>
                      <td className={tdr}>{formatVnd(p.totals.returns)}</td>
                      <td className={`${tdr} ${negCls(p.totals.net)}`}>
                        {formatVnd(p.totals.net)}
                      </td>
                    </tr>
                  ))}
                  <tr className="border-t border-slate-300 font-medium" data-testid="sales-total">
                    <td className={td}>{vi.reports.total}</td>
                    <td className={tdr}>{s.invoice_count}</td>
                    <td className={tdr}>{formatVnd(s.gross)}</td>
                    <td className={tdr}>{formatVnd(s.discount)}</td>
                    <td className={tdr}>{formatVnd(s.sales)}</td>
                    <td className={tdr}>{formatVnd(s.returns)}</td>
                    <td className={`${tdr} ${negCls(s.net)}`}>{formatVnd(s.net)}</td>
                  </tr>
                </tbody>
              </table>
            </div>
          </Section>
          <div className="grid grid-cols-1 gap-3 xl:grid-cols-3">
            <Payments r={r} />
            <PartyTable title={t.byCashier} rows={r.by_cashier} />
            <PartyTable title={t.byDevice} rows={r.by_device} />
          </div>
        </>
      )}
    </div>
  );
}
