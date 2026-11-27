import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ArrowLeft, Lock, Search } from 'lucide-react';
import { useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { Field } from '@/components/Field';
import { MilliInput } from '@/components/NumberInputs';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { useBarcodeScanner } from '@/hooks/useBarcodeScanner';
import { useWriteLock } from '@/hooks/useWriteLock';
import { definitelyNotSaved, errorMessage, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import { formatDateTime, formatQty, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { uuid7 } from '@/lib/uuid7';
import { vi } from '@/locales/vi';
import { normalizeInvoiceCode, refundAmount, returnQtyError, returnable } from './returnModel';
import type {
  CreateSaleReturn,
  Invoice,
  InvoicePage,
  SaleRefundMethod,
  SaleReturn,
} from './returnModel';

const t = vi.sales.returnPage;
const METHODS: SaleRefundMethod[] = ['cash', 'transfer', 'debt'];

type Submit = 'idle' | 'sending' | 'unknown';

/**
 * Form trả hàng của một hoá đơn. `id` phiếu (UUID v7) sinh khi mở form; lỗi mạng / 5xx (chưa rõ
 * kết quả) thì khoá form và "Thử lại" gửi lại đúng `body` cũ — máy chính không ghi trùng.
 */
function ReturnForm({
  invoice,
  onLockedChange,
}: {
  invoice: Invoice;
  onLockedChange: (locked: boolean) => void;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [clientId] = useState(uuid7);
  const [qty, setQty] = useState<Record<string, number>>({});
  const [method, setMethod] = useState<SaleRefundMethod>('cash');
  const [note, setNote] = useState('');
  const [submit, setSubmit] = useState<Submit>('idle');
  const [pending, setPending] = useState<CreateSaleReturn | null>(null);
  const [error, setError] = useState<string | null>(null);
  const locked = submit !== 'idle';
  const writeLocked = useWriteLock();

  const rows = invoice.lines.map((l) => {
    const q = qty[l.id] ?? 0;
    const err = returnQtyError(l, q);
    return { line: l, q, err, amount: err ? 0 : refundAmount(l, q) };
  });
  const total = rows.reduce((s, r) => s + r.amount, 0);
  const hasErrors = rows.some((r) => r.err);
  const chosen = rows.filter((r) => r.q > 0);
  const nothingLeft = rows.every((r) => returnable(r.line) === 0);

  function setLocked(s: Submit) {
    setSubmit(s);
    onLockedChange(s !== 'idle');
  }

  async function send(body: CreateSaleReturn) {
    setLocked('sending');
    setError(null);
    let r: SaleReturn;
    try {
      r = await api.post<SaleReturn>('/api/v1/sale-returns', body);
    } catch (e) {
      // 4xx: máy chính đã xét id và không ghi; `OFFLINE`: chưa gửi (trừ khi lần trước chưa rõ).
      if (definitelyNotSaved(e, pending !== null)) {
        setPending(null);
        setLocked('idle');
        setError(reasonMessage(e));
      } else {
        setPending(body);
        setLocked('unknown');
        toast.error(t.unknownToast);
      }
      return;
    }
    onLockedChange(false);
    invalidateSales(qc);
    toast.success(r.replayed ? t.replayed(r.code) : t.created(r.code));
    void navigate(`/sale-returns/${r.id}`, { replace: true });
  }

  function complete() {
    if (locked) return;
    if (chosen.length === 0) {
      setError(t.emptyLines);
      return;
    }
    if (hasErrors) return;
    void send({
      id: clientId,
      invoice_id: invoice.id,
      lines: chosen.map((r) => ({ invoice_line_id: r.line.id, qty_milli: r.q })),
      refund_method: method,
      note: note.trim() || null,
    });
  }

  const th = 'px-3 py-2 text-left font-medium text-slate-600';
  return (
    <>
      {submit === 'unknown' && (
        <div
          role="alert"
          className="flex items-center gap-3 rounded border border-amber-300 bg-amber-50 px-4 py-2 text-amber-900"
        >
          <Lock size={16} />
          <span className="flex-1">{t.unknown}</span>
          <button
            type="button"
            className={btnPrimary}
            onClick={() => pending && void send(pending)}
          >
            {vi.common.retry}
          </button>
        </div>
      )}
      {submit === 'sending' && (
        <div className="rounded border border-blue-200 bg-blue-50 px-4 py-2 text-blue-800">
          {t.sending}
        </div>
      )}

      <div className="flex flex-wrap items-center gap-3 rounded-lg bg-white p-3 shadow-sm">
        <Link to={`/invoices/${invoice.id}`} className="font-medium text-blue-700 hover:underline">
          {t.invoice(invoice.code, formatDateTime(invoice.created_at))}
        </Link>
        <span>{invoice.customer_name ?? vi.sales.walkIn}</span>
        {invoice.customer_phone && <span className="text-slate-500">{invoice.customer_phone}</span>}
        <span className="ml-auto">{formatVnd(invoice.total)}</span>
      </div>

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} min-w-[14rem]`}>{t.product}</th>
              <th className={`${th} w-28 text-right`}>{t.bought}</th>
              <th className={`${th} w-28 text-right`}>{t.returnedBefore}</th>
              <th className={`${th} w-40 text-right`}>{t.qty}</th>
              <th className={`${th} w-32 text-right`}>{t.amount}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map(({ line: l, q, err, amount }) => {
              const max = returnable(l);
              return (
                <tr key={l.id} className="border-b border-slate-100 align-top">
                  <td className="px-3 py-2">
                    <div>{l.product_name}</div>
                    <div className="font-mono text-xs text-slate-500">
                      {l.sku} · {formatVnd(l.net_total)}
                    </div>
                  </td>
                  <td className="px-3 py-2 text-right">{formatQty(l.qty_milli, l.unit_name)}</td>
                  <td className="px-3 py-2 text-right text-slate-500">
                    {l.returned_qty_milli > 0 ? formatQty(l.returned_qty_milli, l.unit_name) : ''}
                  </td>
                  <td className="px-3 py-1.5">
                    <MilliInput
                      aria-label={t.qtyOf(l.product_name)}
                      value={q}
                      disabled={locked || max === 0}
                      invalid={Boolean(err)}
                      onChange={(n) => {
                        setError(null);
                        setQty((m) => ({ ...m, [l.id]: n }));
                      }}
                    />
                    {err && (
                      <p className="mt-1 text-right text-xs text-red-600">
                        {err === 'over'
                          ? t.overReturnable(formatQty(max, l.unit_name))
                          : t.notDivisible}
                      </p>
                    )}
                  </td>
                  <td className="px-3 py-2 text-right font-medium">
                    {q > 0 && !err ? formatVnd(amount) : ''}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
        {nothingLeft && <p className="p-4 text-slate-500">{t.nothingLeft}</p>}
      </div>

      <div className="flex flex-wrap items-end gap-4 rounded-lg bg-white p-3 shadow-sm">
        <button
          type="button"
          disabled={locked || nothingLeft}
          onClick={() => {
            setError(null);
            setQty(Object.fromEntries(invoice.lines.map((l) => [l.id, returnable(l)])));
          }}
          className={btnSecondary}
        >
          {t.returnAll}
        </button>
        <Field label={t.refundMethod}>
          <select
            value={method}
            disabled={locked}
            onChange={(e) => setMethod(e.target.value as SaleRefundMethod)}
            className={`${inputCls} w-44`}
          >
            {METHODS.filter((m) => m !== 'debt' || invoice.customer_id).map((m) => (
              <option key={m} value={m}>
                {vi.sales.refundMethod[m]}
              </option>
            ))}
          </select>
        </Field>
        <Field label={t.note} className="min-w-[12rem] flex-1">
          <input
            value={note}
            maxLength={500}
            disabled={locked}
            onChange={(e) => setNote(e.target.value)}
            className={inputCls}
          />
        </Field>
        <div className="ml-auto text-right">
          <div className="text-slate-600">{t.total}</div>
          <div className="text-xl font-semibold text-blue-700">{formatVnd(total)}</div>
        </div>
        <button
          type="button"
          onClick={complete}
          disabled={locked || writeLocked || hasErrors || nothingLeft}
          className={`${btnPrimary} py-2`}
        >
          {t.submit}
        </button>
        {!invoice.customer_id && (
          <p className="w-full text-xs text-slate-500">{t.debtNeedsCustomer}</p>
        )}
        {error && (
          <p role="alert" className="w-full text-red-600">
            {error}
          </p>
        )}
      </div>
    </>
  );
}

function SaleReturnContent() {
  const api = useApi();
  const [params, setParams] = useSearchParams();
  const invoiceId = params.get('invoice') ?? '';
  const [code, setCode] = useState('');
  const [findError, setFindError] = useState<string | null>(null);
  const [finding, setFinding] = useState(false);
  const [locked, setLocked] = useState(false);

  const inv = useQuery({
    queryKey: ['invoice', invoiceId],
    queryFn: () => api.get<Invoice>(`/api/v1/invoices/${invoiceId}`),
    enabled: invoiceId !== '',
    retry: false,
    // Số đã trả phải mới để chặn đúng trần.
    staleTime: 0,
  });

  /** Mã HD quét / gõ: khớp đúng một hoá đơn thì mở hoá đơn đó. */
  async function find(raw: string) {
    const c = normalizeInvoiceCode(raw);
    if (c === '' || locked) return;
    setFinding(true);
    setFindError(null);
    try {
      const page = await api.get<InvoicePage>('/api/v1/invoices', { q: c, limit: 5 });
      const hits = page.items.filter((i) => i.code.toUpperCase() === c);
      if (hits.length !== 1) {
        setFindError(t.notFound(c));
        return;
      }
      setCode('');
      setParams({ invoice: hits[0]!.id }, { replace: true });
    } catch (e) {
      setFindError(errorMessage(e));
    } finally {
      setFinding(false);
    }
  }

  useBarcodeScanner((c) => void find(c), { enabled: !locked });

  const invoice = inv.data;
  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <Link
          to="/sale-returns"
          aria-label={t.back}
          title={t.back}
          className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
        >
          <ArrowLeft size={16} />
        </Link>
        <h1 className="mr-auto text-lg font-semibold">{t.title}</h1>
      </div>
      <form
        className="flex flex-wrap items-center gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          void find(code);
        }}
      >
        <div className="relative w-96">
          <Search size={14} className="absolute top-2.5 left-2.5 text-slate-400" />
          <input
            autoFocus
            aria-label={t.invoiceCode}
            placeholder={t.invoicePlaceholder}
            value={code}
            disabled={locked}
            onChange={(e) => setCode(e.target.value)}
            className={`${inputCls} pl-8 font-mono`}
          />
        </div>
        <button type="submit" disabled={locked || finding} className={btnSecondary}>
          {t.find}
        </button>
        {findError && (
          <p role="alert" className="text-red-600">
            {findError}
          </p>
        )}
      </form>

      {invoiceId !== '' && inv.isPending && (
        <p className="text-slate-500">{vi.catalog.common.loading}</p>
      )}
      {inv.isError && <p className="text-red-600">{errorMessage(inv.error)}</p>}
      {invoice && invoice.status === 'cancelled' && (
        <p role="alert" className="text-red-600">
          {t.invoiceCancelled(invoice.code)}
        </p>
      )}
      {invoice && invoice.status === 'completed' && (
        <ReturnForm key={invoice.id} invoice={invoice} onLockedChange={setLocked} />
      )}
    </div>
  );
}

export function SaleReturnPage() {
  return (
    <RequirePermission perm="sale.return">
      <SaleReturnContent />
    </RequirePermission>
  );
}
