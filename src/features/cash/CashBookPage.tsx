import { useInfiniteQuery, useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { useSearchParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { todayLocal } from '@/features/sales/returnModel';
import { useApi } from '@/lib/api/hooks';
import { formatDateTime, formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { CashEntryDialog } from './CashEntryDialog';
import { CashEntryTable } from './CashEntryTable';
import { useCurrentShift } from './cashModel';
import type { CashBook, PayMethod, ShiftPage } from './cashModel';

const t = vi.cash.book;
const PAGE_SIZE = 100;
/** Giá trị ô Quỹ: `all`, `store` hoặc `shift:<id>`. */
type FundValue = string;

function Total({ label, value, cls }: { label: string; value: number; cls: string }) {
  return (
    <div className="rounded-lg bg-white px-4 py-3 shadow-sm">
      <div className="text-slate-500">{label}</div>
      <div className={`text-base font-semibold ${cls}`}>{formatVnd(value)}</div>
    </div>
  );
}

function CashBookContent() {
  const api = useApi();
  const [params] = useSearchParams();
  const viewAll = useSession((s) => s.can('cash.view_all_shifts'));
  const canEntry = useSession((s) => s.can('cash.entry'));
  const canShift = useSession((s) => s.can('cash.shift'));
  const current = useCurrentShift();
  const [picked, setPicked] = useState<FundValue | null>(() => {
    const id = params.get('shift_id');
    return id ? `shift:${id}` : null;
  });
  const [from, setFrom] = useState(todayLocal);
  const [to, setTo] = useState(todayLocal);
  const [kind, setKind] = useState('');
  const [method, setMethod] = useState<PayMethod | ''>('');
  const [dialog, setDialog] = useState<'receipt' | 'payment' | null>(null);

  // Ca gần đây để chọn sổ của một ca (chỉ người xem được mọi ca).
  const recent = useQuery({
    queryKey: ['shifts', { limit: 30 }],
    queryFn: () => api.get<ShiftPage>('/api/v1/shifts', { limit: 30 }),
    enabled: viewAll,
  });
  const ownShift = current.data ? `shift:${current.data.id}` : null;
  // Thiếu `cash.view_all_shifts` thì chỉ xem được sổ ca đang mở của quầy này.
  const fund: FundValue | null = viewAll ? (picked ?? 'all') : ownShift;
  const shiftId = fund?.startsWith('shift:') ? fund.slice(6) : '';
  const byDate = shiftId === '';
  const filters = {
    fund: shiftId ? 'shift' : (fund ?? ''),
    shift_id: shiftId,
    from: byDate ? from : '',
    to: byDate ? to : '',
    kind,
    method,
  };
  const book = useInfiniteQuery({
    queryKey: ['cash-book', filters],
    queryFn: ({ pageParam }) =>
      api.get<CashBook>('/api/v1/cash-entries', {
        ...filters,
        cursor: pageParam,
        limit: PAGE_SIZE,
      }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (p) => p.next_cursor ?? undefined,
    enabled: fund !== null,
  });
  const rows = book.data?.pages.flatMap((p) => p.items) ?? [];
  const first = book.data?.pages[0];

  const shiftOptions = (recent.data?.items ?? []).filter((s) => s.id !== current.data?.id);
  const pickedKnown =
    !shiftId || shiftId === current.data?.id || shiftOptions.some((s) => s.id === shiftId);

  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex items-center justify-between gap-3">
        <h1 className="text-lg font-semibold">{t.title}</h1>
        {canEntry && (
          <div className="flex gap-2">
            <button type="button" className={btnPrimary} onClick={() => setDialog('receipt')}>
              {t.newReceipt}
            </button>
            <button type="button" className={btnSecondary} onClick={() => setDialog('payment')}>
              {t.newPayment}
            </button>
          </div>
        )}
      </div>

      {!viewAll && (!canShift || (current.isSuccess && !current.data)) && (
        <p className="rounded bg-amber-50 px-3 py-2 text-amber-800">{t.needShift}</p>
      )}
      {!viewAll && current.data && <p className="text-slate-500">{t.ownShiftOnly}</p>}

      {fund !== null && (
        <>
          <div className="flex flex-wrap items-center gap-3">
            <label className="flex items-center gap-2">
              <span className="text-slate-600">{t.fund}</span>
              <select
                aria-label={t.fund}
                value={fund}
                disabled={!viewAll}
                onChange={(e) => setPicked(e.target.value)}
                className={`${inputCls} w-72`}
              >
                {viewAll && <option value="all">{t.allFunds}</option>}
                {viewAll && <option value="store">{vi.cash.storeFund}</option>}
                {ownShift && <option value={ownShift}>{t.thisShift}</option>}
                {viewAll &&
                  shiftOptions.map((s) => (
                    <option key={s.id} value={`shift:${s.id}`}>
                      {t.shiftOption(s.device_name, formatDateTime(s.opened_at))}
                    </option>
                  ))}
                {!pickedKnown && <option value={fund}>{t.pickedShift}</option>}
              </select>
            </label>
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
            <select
              aria-label={t.kind}
              value={kind}
              onChange={(e) => setKind(e.target.value)}
              className={`${inputCls} w-36`}
            >
              <option value="">{`${t.kind}: ${t.all}`}</option>
              <option value="receipt">{vi.cash.kind.receipt}</option>
              <option value="payment">{vi.cash.kind.payment}</option>
            </select>
            <select
              aria-label={t.method}
              value={method}
              onChange={(e) => setMethod(e.target.value as PayMethod | '')}
              className={`${inputCls} w-44`}
            >
              <option value="">{`${t.method}: ${t.all}`}</option>
              {(['cash', 'transfer'] as const).map((m) => (
                <option key={m} value={m}>
                  {vi.purchasing.payMethod[m]}
                </option>
              ))}
            </select>
          </div>

          {first && (
            <div
              data-testid="cash-totals"
              className="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-5"
            >
              <Total
                label={t.receiptsCash}
                value={first.totals.receipts_cash}
                cls="text-emerald-700"
              />
              <Total label={t.paymentsCash} value={first.totals.payments_cash} cls="text-red-600" />
              <Total
                label={t.receiptsTransfer}
                value={first.totals.receipts_transfer}
                cls="text-emerald-700"
              />
              <Total
                label={t.paymentsTransfer}
                value={first.totals.payments_transfer}
                cls="text-red-600"
              />
              {/* Chỉ người có cash.view_all_shifts mới nhận số dư quỹ cửa hàng. */}
              {first.store_fund_cash_balance != null && (
                <Total label={t.storeBalance} value={first.store_fund_cash_balance} cls="" />
              )}
            </div>
          )}

          <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
            <CashEntryTable rows={rows} />
            {book.isPending && <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>}
            {book.isError && <p className="p-4 text-red-600">{vi.catalog.common.loadFailed}</p>}
            {book.isSuccess && rows.length === 0 && <p className="p-4 text-slate-500">{t.empty}</p>}
            {book.hasNextPage && (
              <div className="p-3">
                <button
                  type="button"
                  className={btnSecondary}
                  disabled={book.isFetchingNextPage}
                  onClick={() => void book.fetchNextPage()}
                >
                  {vi.catalog.common.loadMore}
                </button>
              </div>
            )}
          </div>
        </>
      )}

      {dialog && <CashEntryDialog kind={dialog} onClose={() => setDialog(null)} />}
    </div>
  );
}

/** Sổ quỹ: xem cần `cash.view_all_shifts` (hoặc sổ ca của quầy này), lập phiếu cần `cash.entry`. */
export function CashBookPage() {
  return (
    <RequirePermission perm={['cash.view_all_shifts', 'cash.entry']}>
      <CashBookContent />
    </RequirePermission>
  );
}
