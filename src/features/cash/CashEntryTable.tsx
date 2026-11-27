import { Link } from 'react-router';
import { formatDateTime, formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { cashRefLink } from './cashModel';
import type { CashBookEntry } from './cashModel';

const t = vi.cash.book;
const th = 'px-3 py-2 text-left font-medium text-slate-600';
const td = 'px-3 py-2';

/** Bảng phiếu thu / chi (sổ quỹ, chi tiết ca); mã chứng từ gốc có link sang chứng từ. */
export function CashEntryTable({
  rows,
  showFund = true,
}: {
  rows: readonly CashBookEntry[];
  /** Hiện cột Quỹ (két ca / quỹ cửa hàng). */
  showFund?: boolean;
}) {
  return (
    <table className="w-full min-w-[64rem] border-collapse">
      <thead className="bg-slate-50">
        <tr className="border-b border-slate-200">
          <th className={`${th} w-28`}>{t.code}</th>
          <th className={`${th} w-36`}>{t.time}</th>
          <th className={`${th} w-36`}>{t.category}</th>
          {showFund && <th className={`${th} w-28`}>{t.source}</th>}
          <th className={`${th} w-40`}>{t.doc}</th>
          <th className={th}>{t.partner}</th>
          <th className={`${th} w-32`}>{t.createdBy}</th>
          <th className={`${th} w-28`}>{t.method}</th>
          <th className={`${th} w-32 text-right`}>{t.amount}</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((e) => {
          const to = cashRefLink(e.ref_type, e.ref_id);
          const receipt = e.kind === 'receipt';
          return (
            <tr key={e.id} className="border-b border-slate-100 align-top">
              <td className={`${td} font-mono text-xs`}>{e.code}</td>
              <td className={td}>{formatDateTime(e.created_at)}</td>
              <td className={td}>{vi.cashCategory[e.category] ?? e.category}</td>
              {showFund && (
                <td className={td}>{e.shift_id ? vi.cash.shiftFund : vi.cash.storeFund}</td>
              )}
              <td className={`${td} text-xs`}>
                {e.ref_code &&
                  (to ? (
                    <Link to={to} className="font-mono text-blue-700 hover:underline">
                      {e.ref_code}
                    </Link>
                  ) : (
                    <span className="font-mono">{e.ref_code}</span>
                  ))}
              </td>
              <td className={td}>
                <span>{e.partner_name ?? ''}</span>
                {e.note && <span className="block text-slate-500">{e.note}</span>}
              </td>
              <td className={`${td} truncate`}>{e.created_by_name ?? ''}</td>
              <td className={td}>{vi.purchasing.payMethod[e.method]}</td>
              <td
                className={`${td} text-right font-medium ${receipt ? 'text-emerald-700' : 'text-red-600'}`}
              >
                {receipt ? `+${formatVnd(e.amount)}` : `-${formatVnd(e.amount)}`}
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}
