// Tổng quan (`/overview`, trang mặc định desktop, T22): mỗi phần chỉ có khi `OverviewDto` có
// (máy chính lọc theo quyền, thiếu quyền thì vắng hẳn — không vẽ thẻ, không hiện số 0).
// Tự làm mới theo sự kiện bán hàng / kho / ca / sổ quỹ (T13).
import { useQuery } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { Link } from 'react-router';
import { BarChart } from '@/components/charts/BarChart';
import { btnSecondary } from '@/components/styles';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import {
  formatDate,
  formatDateTime,
  formatStockQty,
  formatVnd,
  formatVndShort,
} from '@/lib/format';
import { vi } from '@/locales/vi';
import { formatPct, marginPct, overviewSeries, pctChange } from './reportModel';
import type { Overview, OverviewDay, SalesTotals } from './reportModel';

const t = vi.overview;

function Card({
  title,
  action,
  children,
  className = '',
}: {
  title: string;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section
      aria-label={title}
      className={`flex min-w-0 flex-col gap-2 rounded border border-slate-200 bg-white p-4 ${className}`}
    >
      <div className="flex items-center justify-between gap-2">
        <h2 className="font-medium text-slate-700">{title}</h2>
        {action}
      </div>
      {children}
    </section>
  );
}

function SalesCard({ today, yesterday }: { today: SalesTotals; yesterday?: SalesTotals | null }) {
  const pct = yesterday ? pctChange(today.net, yesterday.net) : null;
  return (
    <Card title={t.todaySales}>
      <p className="text-2xl font-semibold" title={t.netHint} data-testid="today-net">
        {formatVnd(today.net)}
      </p>
      <p className="text-slate-600">
        {t.invoices(today.invoice_count)}
        {today.return_count > 0 && ` · ${t.returns(today.return_count, formatVnd(today.returns))}`}
      </p>
      {yesterday && (
        <p className="text-slate-600">
          {pct === null ? (
            t.noYesterday
          ) : (
            <span
              className={pct > 0 ? 'text-emerald-700' : pct < 0 ? 'text-red-600' : 'text-slate-600'}
            >
              {t.vsYesterday(formatPct(pct))}
            </span>
          )}{' '}
          <span className="text-slate-400">({t.yesterday(formatVnd(yesterday.net))})</span>
        </p>
      )}
    </Card>
  );
}

function ProfitCard({ today }: { today: SalesTotals & { profit: number } }) {
  const margin = marginPct(today.profit, today.net);
  return (
    <Card title={t.todayProfit}>
      <p
        className={`text-2xl font-semibold ${today.profit < 0 ? 'text-red-600' : ''}`}
        data-testid="today-profit"
      >
        {formatVnd(today.profit)}
      </p>
      {margin && <p className="text-slate-600">{t.margin(margin)}</p>}
    </Card>
  );
}

function ChartCard({ days }: { days: OverviewDay[] }) {
  const sum = (f: (d: OverviewDay) => number) => days.reduce((s, d) => s + f(d), 0);
  const th = 'px-2 py-1 text-right font-medium text-slate-600';
  const td = 'px-2 py-1 text-right';
  return (
    <Card title={t.chartTitle} className="lg:col-span-2">
      <BarChart
        data={overviewSeries(days)}
        format={formatVndShort}
        ariaLabel={t.chartAria}
        valueName={t.net}
        height={220}
      />
      <details>
        <summary className="cursor-pointer text-blue-700">{t.showTable}</summary>
        <div className="mt-2 max-h-72 overflow-auto">
          <table className="w-full border-collapse">
            <thead className="sticky top-0 bg-slate-50">
              <tr>
                <th className={`${th} text-left`}>{t.day}</th>
                <th className={th}>{t.invoiceCount}</th>
                <th className={th}>{t.sales}</th>
                <th className={th}>{t.returnsCol}</th>
                <th className={th}>{t.net}</th>
              </tr>
            </thead>
            <tbody>
              {[...days].reverse().map((d) => (
                <tr key={d.period.key} className="border-t border-slate-100">
                  <td className="px-2 py-1">{d.period.label}</td>
                  <td className={td}>{d.invoice_count}</td>
                  <td className={td}>{formatVnd(d.sales)}</td>
                  <td className={td}>{formatVnd(d.returns)}</td>
                  <td className={`${td} ${d.net < 0 ? 'text-red-600' : ''}`}>{formatVnd(d.net)}</td>
                </tr>
              ))}
              <tr className="border-t border-slate-300 font-medium">
                <td className="px-2 py-1">{t.total}</td>
                <td className={td}>{sum((d) => d.invoice_count)}</td>
                <td className={td}>{formatVnd(sum((d) => d.sales))}</td>
                <td className={td}>{formatVnd(sum((d) => d.returns))}</td>
                <td className={td}>{formatVnd(sum((d) => d.net))}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </details>
    </Card>
  );
}

const viewAll = (to: string) => (
  <Link to={to} className="text-blue-700 hover:underline">
    {t.viewAll}
  </Link>
);

function LowStockCard({ low }: { low: NonNullable<Overview['low_stock']> }) {
  return (
    <Card title={t.lowStock} action={viewAll('/stock?below_min=1')}>
      {low.count === 0 ? (
        <p className="text-slate-500">{t.lowStockEmpty}</p>
      ) : (
        <>
          <p className="text-amber-700">{t.lowStockCount(low.count)}</p>
          <table className="w-full border-collapse">
            <thead>
              <tr className="text-slate-600">
                <th className="py-1 text-left font-medium">{t.product}</th>
                <th className="py-1 text-right font-medium">{t.stock}</th>
                <th className="py-1 text-right font-medium">{t.min}</th>
              </tr>
            </thead>
            <tbody>
              {low.top.map((r) => (
                <tr key={r.product_id} className="border-t border-slate-100">
                  <td className="py-1">
                    {r.name} <span className="text-xs text-slate-400">{r.sku}</span>
                  </td>
                  <td className="py-1 text-right text-amber-700">
                    {formatStockQty(r.qty_milli, r.display_units)}
                  </td>
                  <td className="py-1 text-right text-slate-500">
                    {formatStockQty(r.min_stock_milli, r.display_units)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
    </Card>
  );
}

function ExpiringCard({ exp }: { exp: NonNullable<Overview['expiring']> }) {
  const none = exp.expired_count === 0 && exp.expiring_count === 0;
  return (
    <Card title={t.expiring} action={viewAll('/stock?tab=expiry')}>
      {none ? (
        <p className="text-slate-500">{t.expiringEmpty}</p>
      ) : (
        <>
          <p className="text-amber-700">
            {t.expiringCount(exp.expired_count, exp.expiring_count, exp.threshold_days)}
          </p>
          <table className="w-full border-collapse">
            <thead>
              <tr className="text-slate-600">
                <th className="py-1 text-left font-medium">{t.product}</th>
                <th className="py-1 text-left font-medium">{t.expiry}</th>
                <th className="py-1 text-right font-medium">{t.stock}</th>
              </tr>
            </thead>
            <tbody>
              {exp.top.map((l) => (
                <tr
                  key={l.lot_id}
                  className={`border-t border-slate-100 ${l.days_left < 0 ? 'text-red-600' : ''}`}
                >
                  <td className="py-1">
                    {l.name}
                    {l.lot_no && <span className="text-xs text-slate-400"> · {l.lot_no}</span>}
                  </td>
                  <td className="py-1">
                    {formatDate(l.expiry_date)}{' '}
                    <span className="text-xs">({vi.daysLeft(l.days_left)})</span>
                  </td>
                  <td className="py-1 text-right">
                    {formatStockQty(l.qty_milli, l.display_units)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
    </Card>
  );
}

function ShiftsCard({ shifts }: { shifts: NonNullable<Overview['open_shifts']> }) {
  return (
    <Card title={t.openShifts} action={viewAll('/shifts')}>
      {shifts.length === 0 ? (
        <p className="text-slate-500">{t.openShiftsEmpty}</p>
      ) : (
        <table className="w-full border-collapse">
          <thead>
            <tr className="text-slate-600">
              <th className="py-1 text-left font-medium">{t.device}</th>
              <th className="py-1 text-left font-medium">{t.openedBy}</th>
              <th className="py-1 text-left font-medium">{t.openedAt}</th>
              <th className="py-1 text-right font-medium">{t.expectedCash}</th>
            </tr>
          </thead>
          <tbody>
            {shifts.map((s) => (
              <tr key={s.id} className="border-t border-slate-100">
                <td className="py-1">
                  <Link to={`/shifts?id=${encodeURIComponent(s.id)}`} className="text-blue-700">
                    {s.device_name}
                  </Link>
                </td>
                <td className="py-1">{s.opened_by_name}</td>
                <td className="py-1">{formatDateTime(s.opened_at)}</td>
                <td className="py-1 text-right">{formatVnd(s.totals.expected_cash)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Card>
  );
}

export function OverviewPage() {
  const api = useApi();
  const q = useQuery({
    queryKey: ['overview'],
    queryFn: () => api.get<Overview>('/api/v1/reports/overview'),
  });
  const o = q.data;

  let body: ReactNode;
  if (q.isPending) body = <p className="text-slate-500">{vi.app.loading}</p>;
  else if (!o) {
    body = (
      <div className="space-y-2">
        <p className="text-red-600">
          {t.loadFailed}: {errorMessage(q.error)}
        </p>
        <button type="button" className={btnSecondary} onClick={() => void q.refetch()}>
          {vi.common.retry}
        </button>
      </div>
    );
  } else {
    const today = o.today;
    const profit = today?.profit;
    const cards = [
      today && <SalesCard key="sales" today={today} yesterday={o.yesterday} />,
      today && profit != null && <ProfitCard key="profit" today={{ ...today, profit }} />,
      o.last_30_days && <ChartCard key="chart" days={o.last_30_days} />,
      o.low_stock && <LowStockCard key="low" low={o.low_stock} />,
      o.expiring && <ExpiringCard key="exp" exp={o.expiring} />,
      o.open_shifts && <ShiftsCard key="shifts" shifts={o.open_shifts} />,
    ].filter(Boolean);
    body =
      cards.length === 0 ? (
        <p className="text-slate-500">{t.empty}</p>
      ) : (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">{cards}</div>
      );
  }

  return (
    <div className="flex flex-col gap-4 p-4">
      <div className="flex items-baseline gap-3">
        <h1 className="text-lg font-semibold">{t.title}</h1>
        <span className="text-slate-400">{t.updated}</span>
      </div>
      {body}
    </div>
  );
}
