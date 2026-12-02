// Tab Công nợ (`partner.view`): khách hàng / nhà cung cấp (NCC cần thêm `product.view_cost`),
// đầu kỳ, phát sinh tăng / giảm, cuối kỳ; link tới khách / NCC.
import { Link } from 'react-router';
import { inlineInputCls } from '@/components/styles';
import { formatDateTime, formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { ExportButton } from './ExportButton';
import type { DebtReport } from './reportModel';
import { compact, useReport } from './reportQuery';
import type { ReportCtx } from './reportQuery';
import { negCls, td, tdr, th, thr } from './reportStyles';
import { QueryFallback, QueryStatus, SearchBox } from './reportUi';

const t = vi.reports.debts;

export function DebtsTab({ ctx }: { ctx: ReportCtx }) {
  const canSupplier = useSession((s) => s.can('product.view_cost'));
  const party = ctx.param('party') === 'supplier' && canSupplier ? 'supplier' : 'customer';
  const search = ctx.param('q');
  const onlyNonzero = ctx.param('only_nonzero') !== '0';
  const params = compact({
    from: ctx.from,
    to: ctx.to,
    party,
    q: search,
    only_nonzero: onlyNonzero,
  });
  const q = useReport<DebtReport>('debts', 'debts', params);
  const r = q.data;
  const link = (id: string, code: string) =>
    party === 'customer'
      ? `/customers?id=${encodeURIComponent(id)}`
      : `/suppliers?q=${encodeURIComponent(code)}`;

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <select
            aria-label={t.party}
            value={party}
            onChange={(e) =>
              ctx.set({ party: e.target.value === 'supplier' ? 'supplier' : null, q: null })
            }
            className={`${inlineInputCls} w-44`}
          >
            <option value="customer">{t.customer}</option>
            {canSupplier && <option value="supplier">{t.supplier}</option>}
          </select>
          <SearchBox
            key={party}
            value={search}
            onCommit={(v) => ctx.set({ q: v })}
            placeholder={t.search}
          />
          <label className="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={onlyNonzero}
              onChange={(e) => ctx.set({ only_nonzero: e.target.checked ? null : '0' })}
            />
            {t.onlyNonzero}
          </label>
        </div>
        <ExportButton
          path="debts.xlsx"
          query={params}
          fileKind={party === 'customer' ? 'cong-no-khach' : 'cong-no-ncc'}
        />
      </div>
      <QueryStatus q={q} />
      <QueryFallback q={q} />
      {r && (
        <>
          <div className="overflow-x-auto rounded border border-slate-200 bg-white">
            <table className="w-full border-collapse">
              <thead className="bg-slate-50">
                <tr>
                  <th className={th}>{t.code}</th>
                  <th className={th}>{t.name}</th>
                  <th className={th}>{t.phone}</th>
                  <th className={thr}>{t.opening}</th>
                  <th className={thr}>{t.increase}</th>
                  <th className={thr}>{t.decrease}</th>
                  <th className={thr}>{t.closing}</th>
                  <th className={th}>{t.lastActivity}</th>
                </tr>
              </thead>
              <tbody>
                {r.rows.map((row) => (
                  <tr key={row.id} className="border-t border-slate-100">
                    <td className={`${td} font-mono text-xs`}>{row.code}</td>
                    <td className={td}>
                      <Link to={link(row.id, row.code)} className="text-blue-700 hover:underline">
                        {row.name}
                      </Link>
                    </td>
                    <td className={td}>{row.phone}</td>
                    <td className={`${tdr} ${negCls(row.opening)}`}>{formatVnd(row.opening)}</td>
                    <td className={tdr}>{row.increase ? formatVnd(row.increase) : ''}</td>
                    <td className={tdr}>{row.decrease ? formatVnd(row.decrease) : ''}</td>
                    <td className={`${tdr} font-medium ${negCls(row.closing)}`}>
                      {formatVnd(row.closing)}
                    </td>
                    <td className={`${td} text-slate-500`}>
                      {row.last_activity_at ? formatDateTime(row.last_activity_at) : ''}
                    </td>
                  </tr>
                ))}
                {r.rows.length === 0 && (
                  <tr>
                    <td colSpan={8} className={`${td} text-slate-500`}>
                      {vi.reports.empty}
                    </td>
                  </tr>
                )}
                <tr className="border-t border-slate-300 font-medium">
                  <td className={td} />
                  <td className={td}>{vi.reports.total}</td>
                  <td className={td} />
                  <td className={tdr}>{formatVnd(r.totals.opening)}</td>
                  <td className={tdr}>{formatVnd(r.totals.increase)}</td>
                  <td className={tdr}>{formatVnd(r.totals.decrease)}</td>
                  <td className={tdr}>{formatVnd(r.totals.closing)}</td>
                  <td className={td} />
                </tr>
              </tbody>
            </table>
          </div>
          <p className="text-xs text-slate-500">{t.hint}</p>
        </>
      )}
    </div>
  );
}
