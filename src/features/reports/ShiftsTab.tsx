// Tab Ca làm việc (`cash.view_all_shifts`): ca mở trong khoảng (mới trước), doanh thu, tiền mặt
// phải có / đếm được / chênh lệch (đỏ thiếu, xanh thừa như S20); link ngăn kéo ca.
import { Link } from 'react-router';
import { inlineInputCls } from '@/components/styles';
import { diffView } from '@/features/cash/cashModel';
import { formatDateTime, formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { ExportButton } from './ExportButton';
import type { ShiftReport } from './reportModel';
import { compact, useReport } from './reportQuery';
import type { ReportCtx } from './reportQuery';
import { negCls, td, tdr, th, thr } from './reportStyles';
import { QueryFallback, QueryStatus } from './reportUi';

const t = vi.reports.shifts;

export function ShiftsTab({ ctx }: { ctx: ReportCtx }) {
  const deviceId = ctx.param('device_id');
  const params = compact({ from: ctx.from, to: ctx.to, device_id: deviceId });
  const q = useReport<ShiftReport>('shifts', 'shifts', params);
  // Danh sách quầy lấy từ báo cáo chưa lọc quầy (cùng key khi chưa lọc).
  const all = useReport<ShiftReport>('shifts', 'shifts', { from: ctx.from, to: ctx.to });
  const devices = new Map<string, string>();
  for (const row of all.data?.rows ?? []) devices.set(row.shift.device_id, row.shift.device_name);
  const r = q.data;
  const sum = (f: (x: ShiftReport['rows'][number]) => number) =>
    (r?.rows ?? []).reduce((s, x) => s + f(x), 0);

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <select
            aria-label={t.device}
            value={deviceId}
            onChange={(e) => ctx.set({ device_id: e.target.value })}
            className={`${inlineInputCls} w-48`}
          >
            <option value="">{t.allDevices}</option>
            {deviceId && !devices.has(deviceId) && <option value={deviceId}>{deviceId}</option>}
            {[...devices].map(([id, name]) => (
              <option key={id} value={id}>
                {name}
              </option>
            ))}
          </select>
          <span className="text-slate-500">{t.hint}</span>
        </div>
        <ExportButton path="shifts.xlsx" query={params} fileKind="ca-lam-viec" />
      </div>
      <QueryStatus q={q} />
      <QueryFallback q={q} />
      {r && (
        <div className="overflow-x-auto rounded border border-slate-200 bg-white">
          <table className="w-full border-collapse">
            <thead className="bg-slate-50">
              <tr>
                <th className={th}>{t.device}</th>
                <th className={th}>{t.openedAt}</th>
                <th className={th}>{t.openedBy}</th>
                <th className={th}>{t.closedAt}</th>
                <th className={thr}>{t.invoiceCount}</th>
                <th className={thr}>{t.sales}</th>
                <th className={thr}>{t.returns}</th>
                <th className={thr}>{t.net}</th>
                <th className={thr}>{t.expected}</th>
                <th className={thr}>{t.counted}</th>
                <th className={thr}>{t.diff}</th>
                <th className={th}>{t.status}</th>
              </tr>
            </thead>
            <tbody>
              {r.rows.map(({ shift: s, sales, returns, net }) => {
                const closed = Boolean(s.closed_at);
                const diff = diffView(s.diff ?? 0);
                return (
                  <tr key={s.id} className="border-t border-slate-100">
                    <td className={td}>
                      <Link
                        to={`/shifts?id=${encodeURIComponent(s.id)}`}
                        className="text-blue-700 hover:underline"
                      >
                        {s.device_name}
                      </Link>
                    </td>
                    <td className={td}>{formatDateTime(s.opened_at)}</td>
                    <td className={td}>{s.opened_by_name ?? ''}</td>
                    <td className={td}>{s.closed_at ? formatDateTime(s.closed_at) : ''}</td>
                    <td className={tdr}>{s.totals.invoice_count}</td>
                    <td className={tdr}>{formatVnd(sales)}</td>
                    <td className={tdr}>{returns ? formatVnd(returns) : ''}</td>
                    <td className={`${tdr} ${negCls(net)}`}>{formatVnd(net)}</td>
                    <td className={tdr}>{formatVnd(s.expected_cash ?? s.totals.expected_cash)}</td>
                    <td className={tdr}>{closed ? formatVnd(s.counted_cash ?? 0) : ''}</td>
                    <td className={`${tdr} ${closed ? diff.cls : ''}`}>
                      {closed ? diff.text : ''}
                    </td>
                    <td className={td}>
                      <span
                        className={`rounded px-2 py-0.5 text-xs font-medium ${
                          closed ? 'bg-slate-100 text-slate-600' : 'bg-emerald-50 text-emerald-700'
                        }`}
                      >
                        {closed ? t.closed : t.open}
                      </span>
                    </td>
                  </tr>
                );
              })}
              {r.rows.length === 0 && (
                <tr>
                  <td colSpan={12} className={`${td} text-slate-500`}>
                    {vi.reports.empty}
                  </td>
                </tr>
              )}
              <tr className="border-t border-slate-300 font-medium">
                <td className={td} colSpan={4}>
                  {vi.reports.total}
                </td>
                <td className={tdr}>{sum((x) => x.shift.totals.invoice_count)}</td>
                <td className={tdr}>{formatVnd(sum((x) => x.sales))}</td>
                <td className={tdr}>{formatVnd(sum((x) => x.returns))}</td>
                <td className={tdr}>{formatVnd(sum((x) => x.net))}</td>
                <td className={td} colSpan={4} />
              </tr>
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
