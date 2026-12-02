// Phiếu chốt ca khổ A4 (in qua hộp thoại của hệ điều hành, T20): cùng số liệu với phiếu nhiệt
// của `pos-print` (JSON `GET /shifts/{id}/summary`), thêm chỗ ký giao nhận tiền.
import type { ReactNode } from 'react';
import { formatDateTime, formatVnd } from '@/lib/format';
import type { ShiftSummary } from '@/lib/native';
import { vi } from '@/locales/vi';
import { diffView } from './cashModel';

const t = vi.cash.sheet;

function Row({ label, value, strong }: { label: string; value: string; strong?: boolean }) {
  return (
    <tr className={strong ? 'font-semibold' : ''}>
      <td className="py-0.5 pr-3">{label}</td>
      <td className="py-0.5 text-right tabular-nums">{value}</td>
    </tr>
  );
}

function Block({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="break-inside-avoid">
      <h3 className="mb-1 border-b border-black pb-0.5 font-semibold uppercase">{title}</h3>
      {children}
    </section>
  );
}

const neg = (n: number) => (n === 0 ? formatVnd(0) : formatVnd(-n));

export function ShiftCloseSheet({
  summary,
  printedAt = new Date(),
}: {
  summary: ShiftSummary;
  printedAt?: Date;
}) {
  const s = summary.shift;
  const sales = summary.sales;
  const p = summary.payments;
  const closed = Boolean(s.closed_at);
  const expected = s.expected_cash ?? s.totals.expected_cash;
  return (
    <div
      className="print-page text-[10.5pt] leading-snug text-black"
      data-testid="shift-close-sheet"
    >
      <header className="flex items-start justify-between gap-4">
        <div>
          <div className="text-[13pt] font-bold">{summary.store_name}</div>
          {summary.store_address && <div>{summary.store_address}</div>}
          {summary.store_phone && <div>{summary.store_phone}</div>}
        </div>
        <div className="text-right text-[9pt]">
          {`${t.printedAt}: ${formatDateTime(printedAt.toISOString())}`}
        </div>
      </header>
      <h1 className="mt-4 text-center text-[16pt] font-bold">{t.title}</h1>
      {!closed && (
        <p className="text-center text-[12pt] font-semibold" data-testid="sheet-provisional">
          {t.provisional}
        </p>
      )}
      <table className="mx-auto mt-2 mb-4">
        <tbody>
          <Row label={t.device} value={s.device_name} />
          <Row
            label={t.openedAt}
            value={`${formatDateTime(s.opened_at)}${s.opened_by_name ? ` · ${s.opened_by_name}` : ''}`}
          />
          {s.closed_at && (
            <Row
              label={t.closedAt}
              value={`${formatDateTime(s.closed_at)}${s.closed_by_name ? ` · ${s.closed_by_name}` : ''}`}
            />
          )}
        </tbody>
      </table>

      <div className="grid grid-cols-2 gap-x-8 gap-y-4">
        <Block title={t.sales}>
          <table className="w-full">
            <tbody>
              <Row label={t.invoiceCount} value={String(sales.invoice_count)} />
              <Row label={t.gross} value={formatVnd(sales.gross)} />
              {sales.discount !== 0 && <Row label={t.discount} value={neg(sales.discount)} />}
              <Row label={t.revenue} value={formatVnd(sales.sales)} />
              {(sales.return_count !== 0 || sales.returns !== 0) && (
                <Row label={t.returns(sales.return_count)} value={neg(sales.returns)} />
              )}
              <Row label={t.net} value={formatVnd(sales.net)} strong />
            </tbody>
          </table>
        </Block>
        <Block title={t.payments}>
          <table className="w-full">
            <tbody>
              <Row label={t.cash} value={formatVnd(p.cash)} />
              <Row label={t.transfer} value={formatVnd(p.transfer)} />
              <Row label={t.debt} value={formatVnd(p.debt)} />
              {p.refund_cash !== 0 && <Row label={t.refundCash} value={neg(p.refund_cash)} />}
              {p.refund_transfer !== 0 && (
                <Row label={t.refundTransfer} value={neg(p.refund_transfer)} />
              )}
              {p.refund_debt !== 0 && <Row label={t.refundDebt} value={neg(p.refund_debt)} />}
            </tbody>
          </table>
        </Block>

        <Block title={t.cashLines}>
          {summary.cash_lines.length === 0 ? (
            <p>{t.noCashLines}</p>
          ) : (
            <table className="w-full">
              <thead>
                <tr className="text-left">
                  <th className="py-0.5 pr-2 font-medium">{t.category}</th>
                  <th className="py-0.5 pr-2 font-medium">{t.method}</th>
                  <th className="py-0.5 pr-2 text-right font-medium">{t.count}</th>
                  <th className="py-0.5 text-right font-medium">{t.amount}</th>
                </tr>
              </thead>
              <tbody>
                {summary.cash_lines.map((l) => {
                  const payment = l.kind === 'payment';
                  return (
                    <tr key={`${l.kind}-${l.method}-${l.category}`}>
                      <td className="py-0.5 pr-2">
                        {`${vi.cash.kind[l.kind] ?? l.kind} · ${vi.cashCategory[l.category] ?? l.category}`}
                      </td>
                      <td className="py-0.5 pr-2">{vi.purchasing.payMethod[l.method]}</td>
                      <td className="py-0.5 pr-2 text-right tabular-nums">{l.count}</td>
                      <td className="py-0.5 text-right tabular-nums">
                        {payment ? neg(l.amount) : formatVnd(l.amount)}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
        </Block>
        <Block title={t.drawer}>
          <table className="w-full">
            <tbody>
              <Row label={t.opening} value={formatVnd(s.opening_cash)} />
              <Row label={t.cashIn} value={formatVnd(s.totals.cash_receipts)} />
              <Row label={t.cashOut} value={neg(s.totals.cash_payments)} />
              <Row label={t.expected} value={formatVnd(expected)} strong />
              {s.counted_cash != null && (
                <Row label={t.counted} value={formatVnd(s.counted_cash)} />
              )}
              {s.diff != null && <Row label={t.diff} value={diffView(s.diff).text} strong />}
              {closed && <Row label={t.handed} value={formatVnd(s.handed_to_store_fund)} />}
            </tbody>
          </table>
        </Block>
      </div>

      {s.note && <p className="mt-4">{`${t.note}: ${s.note}`}</p>}

      <div className="mt-8 grid grid-cols-2 text-center">
        {[t.signCashier, t.signReceiver].map((who) => (
          <div key={who}>
            <div className="font-semibold">{who}</div>
            <div className="text-[9pt] italic">{vi.print.signHint}</div>
            <div className="h-20" />
          </div>
        ))}
      </div>
    </div>
  );
}
