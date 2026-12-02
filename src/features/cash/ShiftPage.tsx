import { useInfiniteQuery, useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { Drawer } from '@/components/Drawer';
import { MoneyInput } from '@/components/NumberInputs';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { ApiError, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import type { components } from '@/lib/api/schema';
import { formatDateTime, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { CashEntryTable } from './CashEntryTable';
import { CloseShiftDialog } from './CloseShiftDialog';
import { diffView, useCurrentShift } from './cashModel';
import type { CashBook, Shift, ShiftPage as ShiftPageDto } from './cashModel';
import { ShiftPrintActions } from './ShiftPrintActions';

type OpenShiftRequest = components['schemas']['OpenShiftRequest'];

const t = vi.cash.shift;
const PAGE_SIZE = 50;
const cardCls = 'rounded-lg bg-white p-4 shadow-sm';

function Stat({ label, value, cls = '' }: { label: string; value: string; cls?: string }) {
  return (
    <div>
      <div className="text-slate-500">{label}</div>
      <div className={`font-semibold ${cls}`}>{value}</div>
    </div>
  );
}

function ShiftTotals({ shift }: { shift: Shift }) {
  const s = shift.totals;
  return (
    <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
      <Stat label={t.openingCash} value={formatVnd(shift.opening_cash)} />
      <Stat label={t.cashReceipts} value={formatVnd(s.cash_receipts)} cls="text-emerald-700" />
      <Stat label={t.cashPayments} value={formatVnd(s.cash_payments)} cls="text-red-600" />
      <Stat label={t.expected} value={formatVnd(s.expected_cash)} />
      <Stat label={t.invoiceCount} value={String(s.invoice_count)} />
      <Stat
        label={t.transferReceipts}
        value={formatVnd(s.transfer_receipts)}
        cls="text-emerald-700"
      />
      <Stat label={t.transferPayments} value={formatVnd(s.transfer_payments)} cls="text-red-600" />
    </div>
  );
}

function OpenShiftForm() {
  const api = useApi();
  const qc = useQueryClient();
  const [cash, setCash] = useState(0);
  const [note, setNote] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function open() {
    setBusy(true);
    setError(null);
    try {
      const body: OpenShiftRequest = { opening_cash: cash, note: note.trim() || null };
      const s = await api.post<Shift>('/api/v1/shifts', body);
      qc.setQueryData(['shift-current'], s);
      invalidateSales(qc);
      toast.success(t.opened);
    } catch (e) {
      setError(reasonMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form
      className="flex flex-wrap items-end gap-3"
      onSubmit={(e) => {
        e.preventDefault();
        void open();
      }}
    >
      <label className="block w-48 space-y-1">
        <span className="text-slate-600">{t.openingCash}</span>
        <MoneyInput aria-label={t.openingCash} value={cash} onChange={setCash} />
      </label>
      <label className="block min-w-48 flex-1 space-y-1">
        <span className="text-slate-600">{t.note}</span>
        <input
          aria-label={t.note}
          value={note}
          maxLength={500}
          onChange={(e) => setNote(e.target.value)}
          className={inputCls}
        />
      </label>
      <button type="submit" disabled={busy} className={btnPrimary}>
        {t.open}
      </button>
      {error && (
        <p role="alert" className="w-full text-red-600">
          {error}
        </p>
      )}
    </form>
  );
}

function CurrentShiftCard({ onDetail }: { onDetail: (id: string) => void }) {
  const current = useCurrentShift();
  // Ca đang chốt: giữ riêng để hộp chốt ca (và các nút in phiếu sau khi chốt) không biến mất khi
  // ca hiện tại về `null`.
  const [closing, setClosing] = useState<Shift | null>(null);
  const s = current.data;
  return (
    <section className={`${cardCls} space-y-3`} aria-label={t.current}>
      <h2 className="font-semibold">{t.current}</h2>
      {current.isPending && <p className="text-slate-500">{vi.catalog.common.loading}</p>}
      {current.isError && <p className="text-red-600">{vi.catalog.common.loadFailed}</p>}
      {current.isSuccess && !s && (
        <>
          <p className="text-slate-600">{t.noShift}</p>
          <OpenShiftForm />
        </>
      )}
      {s && (
        <>
          <p className="text-slate-600">
            {`${s.device_name} · ${t.openedAt(formatDateTime(s.opened_at), s.opened_by_name ?? '')}`}
          </p>
          <ShiftTotals shift={s} />
          <div className="flex gap-2">
            <button type="button" className={btnPrimary} onClick={() => setClosing(s)}>
              {t.close}
            </button>
            <button type="button" className={btnSecondary} onClick={() => onDetail(s.id)}>
              {t.viewDetail}
            </button>
          </div>
        </>
      )}
      {closing && (
        // Ca còn mở thì truyền bản mới nhất: bán thêm khi hộp đang mở vẫn cập nhật tiền phải có.
        <CloseShiftDialog
          shift={s && s.id === closing.id ? s : closing}
          onClose={() => setClosing(null)}
        />
      )}
    </section>
  );
}

function ShiftEntries({ shiftId }: { shiftId: string }) {
  const api = useApi();
  const q = useQuery({
    queryKey: ['cash-book', { fund: 'shift', shift_id: shiftId }],
    queryFn: () =>
      api.get<CashBook>('/api/v1/cash-entries', { fund: 'shift', shift_id: shiftId, limit: 200 }),
    retry: false,
  });
  if (q.isPending) return <p className="text-slate-500">{vi.catalog.common.loading}</p>;
  if (q.isError)
    return (
      <p className="text-slate-500">
        {q.error instanceof ApiError && q.error.status === 403
          ? t.entriesForbidden
          : vi.catalog.common.loadFailed}
      </p>
    );
  if (q.data.items.length === 0) return <p className="text-slate-500">{t.noEntries}</p>;
  return (
    <div className="overflow-x-auto">
      <CashEntryTable rows={q.data.items} showFund={false} />
    </div>
  );
}

function ShiftDetail({ id }: { id: string }) {
  const api = useApi();
  const [closing, setClosing] = useState(false);
  const q = useQuery({
    queryKey: ['shift', id],
    queryFn: () => api.get<Shift>(`/api/v1/shifts/${encodeURIComponent(id)}`),
  });
  if (q.isPending) return <p className="text-slate-500">{vi.catalog.common.loading}</p>;
  if (q.isError) return <p className="text-red-600">{reasonMessage(q.error)}</p>;
  const s = q.data;
  const closed = Boolean(s.closed_at);
  const diff = diffView(s.diff ?? 0);
  return (
    <div className="space-y-4">
      <div className="space-y-1 text-slate-600">
        <p>{t.openedAt(formatDateTime(s.opened_at), s.opened_by_name ?? '')}</p>
        {closed && (
          <p>{`${t.closedAtCol}: ${formatDateTime(s.closed_at!)}${s.closed_by_name ? ` · ${s.closed_by_name}` : ''}`}</p>
        )}
        {s.note && <p>{`${t.note}: ${s.note}`}</p>}
      </div>
      <ShiftTotals shift={s} />
      {closed && (
        <div className="grid grid-cols-3 gap-3">
          <Stat label={t.counted} value={formatVnd(s.counted_cash ?? 0)} />
          <Stat label={t.diff} value={diff.text} cls={diff.cls} />
          <Stat label={t.handed} value={formatVnd(s.handed_to_store_fund)} />
        </div>
      )}
      <div className="flex flex-wrap gap-2">
        <Link
          to={`/invoices?shift_id=${encodeURIComponent(s.id)}`}
          className={`${btnSecondary} inline-block`}
        >
          {t.invoices}
        </Link>
        {!closed && (
          <button type="button" className={btnPrimary} onClick={() => setClosing(true)}>
            {t.close}
          </button>
        )}
      </div>
      <div role="group" aria-label={vi.cash.print.menu} className="flex flex-wrap gap-2">
        <ShiftPrintActions shiftId={s.id} />
      </div>
      <h3 className="font-medium">{t.cashBook}</h3>
      <ShiftEntries shiftId={s.id} />
      {closing && <CloseShiftDialog shift={s} onClose={() => setClosing(false)} />}
    </div>
  );
}

function ShiftList({ onDetail }: { onDetail: (id: string) => void }) {
  const api = useApi();
  const viewAll = useSession((s) => s.can('cash.view_all_shifts'));
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const filters = { from, to };
  const list = useInfiniteQuery({
    queryKey: ['shifts', filters],
    queryFn: ({ pageParam }) =>
      api.get<ShiftPageDto>('/api/v1/shifts', { ...filters, cursor: pageParam, limit: PAGE_SIZE }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (p) => p.next_cursor ?? undefined,
  });
  const rows = list.data?.pages.flatMap((p) => p.items) ?? [];
  const th = 'px-3 py-2 text-left font-medium text-slate-600';
  const td = 'px-3 py-2';

  return (
    <section className={`${cardCls} space-y-3`} aria-label={t.list}>
      <div className="flex flex-wrap items-center gap-3">
        <h2 className="font-semibold">{t.list}</h2>
        <label className="flex items-center gap-2">
          <span className="text-slate-600">{t.from}</span>
          <input
            type="date"
            value={from}
            max={to || undefined}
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
            onChange={(e) => setTo(e.target.value)}
            className={`${inputCls} w-40`}
          />
        </label>
      </div>
      {!viewAll && <p className="text-slate-500">{t.ownOnly}</p>}
      <div className="overflow-x-auto">
        <table className="w-full min-w-[60rem] border-collapse">
          <thead className="bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={th}>{t.device}</th>
              <th className={th}>{t.openedAtCol}</th>
              <th className={th}>{t.openedBy}</th>
              <th className={th}>{t.closedAtCol}</th>
              <th className={`${th} text-right`}>{t.openingCash}</th>
              <th className={`${th} text-right`}>{t.expected}</th>
              <th className={`${th} text-right`}>{t.counted}</th>
              <th className={`${th} text-right`}>{t.diff}</th>
              <th className={th}>{t.status}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((s) => {
              const closed = Boolean(s.closed_at);
              const diff = diffView(s.diff ?? 0);
              return (
                <tr
                  key={s.id}
                  tabIndex={0}
                  onClick={() => onDetail(s.id)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') onDetail(s.id);
                  }}
                  className="cursor-pointer border-b border-slate-100 hover:bg-blue-50 focus:bg-blue-50 focus:outline-none"
                >
                  <td className={td}>{s.device_name}</td>
                  <td className={td}>{formatDateTime(s.opened_at)}</td>
                  <td className={td}>{s.opened_by_name ?? ''}</td>
                  <td className={td}>{s.closed_at ? formatDateTime(s.closed_at) : ''}</td>
                  <td className={`${td} text-right`}>{formatVnd(s.opening_cash)}</td>
                  <td className={`${td} text-right`}>
                    {formatVnd(s.expected_cash ?? s.totals.expected_cash)}
                  </td>
                  <td className={`${td} text-right`}>
                    {closed ? formatVnd(s.counted_cash ?? 0) : ''}
                  </td>
                  <td className={`${td} text-right ${closed ? diff.cls : ''}`}>
                    {closed ? diff.text : ''}
                  </td>
                  <td className={td}>
                    <span
                      className={`rounded px-2 py-0.5 text-xs font-medium ${
                        closed ? 'bg-slate-100 text-slate-600' : 'bg-emerald-50 text-emerald-700'
                      }`}
                    >
                      {closed ? t.statusClosed : t.statusOpen}
                    </span>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      {list.isPending && <p className="text-slate-500">{vi.catalog.common.loading}</p>}
      {list.isError && <p className="text-red-600">{vi.catalog.common.loadFailed}</p>}
      {list.isSuccess && rows.length === 0 && <p className="text-slate-500">{t.empty}</p>}
      {list.hasNextPage && (
        <button
          type="button"
          className={btnSecondary}
          disabled={list.isFetchingNextPage}
          onClick={() => void list.fetchNextPage()}
        >
          {vi.catalog.common.loadMore}
        </button>
      )}
    </section>
  );
}

function ShiftContent() {
  const [params, setParams] = useSearchParams();
  const detailId = params.get('id');
  const api = useApi();
  const detail = useQuery({
    queryKey: ['shift', detailId],
    queryFn: () => api.get<Shift>(`/api/v1/shifts/${encodeURIComponent(detailId!)}`),
    enabled: Boolean(detailId),
  });
  const open = (id: string) => {
    params.set('id', id);
    setParams(params);
  };
  const title = detail.data
    ? t.detailTitle(detail.data.device_name, formatDateTime(detail.data.opened_at))
    : t.title;
  return (
    <div className="space-y-4 p-4">
      <h1 className="text-lg font-semibold">{t.title}</h1>
      <CurrentShiftCard onDetail={open} />
      <ShiftList onDetail={open} />
      <Drawer
        open={Boolean(detailId)}
        title={title}
        widthClass="w-[56rem]"
        onClose={() => {
          params.delete('id');
          setParams(params, { replace: true });
        }}
      >
        {detailId && <ShiftDetail id={detailId} />}
      </Drawer>
    </div>
  );
}

/** Ca làm việc: ca của quầy này (mở / chốt), danh sách ca và chi tiết ca; cần `cash.shift`. */
export function ShiftPage() {
  return (
    <RequirePermission perm="cash.shift">
      <ShiftContent />
    </RequirePermission>
  );
}
