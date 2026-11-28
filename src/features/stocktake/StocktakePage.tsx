import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ArrowLeft, Trash2 } from 'lucide-react';
import { useEffect, useEffectEvent, useRef, useState } from 'react';
import type { KeyboardEvent } from 'react';
import { Link, useParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { MilliInput } from '@/components/NumberInputs';
import { ProductPicker } from '@/components/ProductPicker';
import type { PickHit } from '@/components/ProductPicker';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import type { BarcodeHit, Product } from '@/features/catalog/productModel';
import { formatDay } from '@/features/purchasing/purchaseModel';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateInventory } from '@/lib/api/invalidate';
import { formatDate, formatDateTime, formatQty, milliToText } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { LotDialog } from './LotDialog';
import type { LotChoice } from './LotDialog';
import { StocktakeStatusBadge } from './StocktakeListPage';
import { diffLineCount, matchesFilter } from './stocktakeModel';
import type { LineFilter, ScanStocktake, Stocktake, StocktakeLine } from './stocktakeModel';

const t = vi.stocktake.form;

type Filter = LineFilter;

/** Hàng theo lô đang chờ chọn lô trước khi gửi lần quét. */
interface LotPrompt {
  product: Product;
  /** Gửi kèm lần quét: mã vạch (đơn vị theo mã) hoặc hàng + đơn vị. */
  scan: Pick<ScanStocktake, 'barcode' | 'product_id' | 'unit_id' | 'qty_milli'>;
  /** Lô vừa đếm của hàng này, chọn sẵn. */
  initial?: LotChoice;
}

/** Ô số đếm theo đơn vị cơ bản: gửi khi Enter hoặc rời ô; để trống = chưa đếm. */
function CountInput({
  value,
  disabled,
  onCommit,
}: {
  value: number | null;
  disabled?: boolean;
  onCommit: (v: number | null) => void;
}) {
  const [text, setText] = useState<string | null>(null);
  const invalid = text !== null && text.trim() !== '' && !/\d/.test(text);

  function commit() {
    if (text === null) return;
    const raw = text.trim();
    setText(null);
    if (raw !== '' && !/\d/.test(raw)) return;
    const v = raw === '' ? null : Math.round(Number(raw.replace(',', '.')) * 1000);
    if (v !== value) onCommit(v);
  }

  function onKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (e.key === 'Enter') {
      e.preventDefault();
      commit();
    } else if (e.key === 'Escape' && text !== null) {
      e.preventDefault();
      e.stopPropagation();
      setText(null);
    }
  }

  return (
    <input
      aria-label={t.counted}
      inputMode="decimal"
      placeholder={t.notCounted}
      value={text ?? (value == null ? '' : milliToText(value))}
      onFocus={(e) => e.currentTarget.select()}
      onChange={(e) => {
        if (/^\d*([.,]\d{0,3})?$/.test(e.target.value)) setText(e.target.value);
      }}
      disabled={disabled}
      onKeyDown={onKeyDown}
      onBlur={commit}
      title={invalid ? t.errors.count : undefined}
      className={`${inputCls} text-right ${invalid ? inputErrCls : ''}`}
    />
  );
}

function lotLabel(l: StocktakeLine): string {
  if (!l.track_lot) return '—';
  // Dòng `stock_lots` lot_id NULL của hàng theo lô (bán vượt tồn): không lô, không hạn.
  if (!l.lot_id && !l.expiry_date) return t.unknownLot;
  const parts = [l.lot_no || t.noLotNo];
  if (l.expiry_date) parts.push(`HSD ${formatDay(l.expiry_date)}`);
  if (!l.lot_id) parts.push(`(${t.newLotPending})`);
  return parts.join(' · ');
}

function StocktakeContent({ id }: { id: string }) {
  const api = useApi();
  const qc = useQueryClient();
  const canBalance = useSession((s) => s.can('stocktake.balance'));
  const key = ['stocktake', id];
  const base = `/api/v1/stocktakes/${id}`;

  const st = useQuery({ queryKey: key, queryFn: () => api.get<Stocktake>(base) });
  const s = st.data;
  const counting = s?.status === 'counting';

  const [perScan, setPerScan] = useState(1000);
  const [code, setCode] = useState('');
  const [filter, setFilter] = useState<Filter>('all');
  const [prompt, setPrompt] = useState<LotPrompt | null>(null);
  const [confirm, setConfirm] = useState<'balance' | 'cancel' | null>(null);
  const writeLocked = useWriteLock();
  const [error, setError] = useState<string | null>(null);
  /** Số đếm vừa gửi, chờ phản hồi: hiện đè lên dữ liệu cũ để ô không nháy. */
  const [sent, setSent] = useState<Record<string, number | null>>({});
  const queue = useRef<Promise<void>>(Promise.resolve());
  /** Lô vừa đếm theo từng hàng: chọn sẵn ở lần quét sau. */
  const lastLot = useRef(new Map<string, LotChoice>());
  const pickerRef = useRef<HTMLInputElement>(null);

  /** Gửi tuần tự để phản hồi (cả phiếu) về đúng thứ tự. */
  function enqueue(run: () => Promise<Stocktake>): Promise<void> {
    const job = queue.current.then(async () => {
      qc.setQueryData(key, await run());
    });
    queue.current = job.catch(() => {});
    return job;
  }

  function report(e: unknown) {
    toast.error(errorMessage(e));
    void qc.invalidateQueries({ queryKey: key });
  }

  function sendScan(body: ScanStocktake) {
    void enqueue(() => api.post<Stocktake>(`${base}/scans`, body)).catch((e) => {
      if (e instanceof ApiError && e.code === 'NOT_FOUND' && body.barcode)
        toast.error(vi.productPicker.barcodeNotFound(body.barcode));
      else report(e);
    });
  }

  function fetchProduct(productId: string) {
    return qc.fetchQuery({
      queryKey: ['product', productId],
      queryFn: () => api.get<Product>(`/api/v1/products/${productId}`),
    });
  }

  function qtyOk(): boolean {
    if (perScan > 0) return true;
    toast.error(t.errors.perScan);
    return false;
  }

  /** Mã từ máy quét hoặc ô nhập mã: hàng theo lô thì hỏi lô trước khi gửi. */
  async function handleCode(raw: string) {
    const barcode = raw.trim();
    if (barcode === '' || !qtyOk()) return;
    const scan = { barcode, qty_milli: perScan };
    let hit: BarcodeHit;
    try {
      hit = await qc.fetchQuery({
        queryKey: ['barcode', barcode],
        queryFn: () => api.get<BarcodeHit>(`/api/v1/barcodes/${encodeURIComponent(barcode)}`),
        staleTime: 60_000,
      });
    } catch (e) {
      if (e instanceof ApiError && e.code === 'NOT_FOUND')
        toast.error(vi.productPicker.barcodeNotFound(barcode));
      // Không tra được (vd. thiếu quyền xem hàng): để máy chính tự xử lý mã.
      else sendScan(scan);
      return;
    }
    let product: Product | undefined;
    try {
      product = await fetchProduct(hit.product_id);
    } catch {
      product = undefined;
    }
    if (product?.track_lot) askLot(product, scan);
    else sendScan(scan);
  }

  async function handlePick(hit: PickHit) {
    if (!qtyOk()) return;
    let product: Product;
    try {
      product = await fetchProduct(hit.product_id);
    } catch (e) {
      toast.error(errorMessage(e));
      return;
    }
    const scan = { product_id: product.id, unit_id: hit.unit_id ?? null, qty_milli: perScan };
    if (product.track_lot) askLot(product, scan);
    else sendScan(scan);
  }

  function askLot(product: Product, scan: LotPrompt['scan']) {
    setPrompt({ product, scan, initial: lastLot.current.get(product.id) });
  }

  function confirmLot(choice: LotChoice) {
    if (!prompt) return;
    lastLot.current.set(prompt.product.id, choice);
    const lot =
      choice.kind === 'existing'
        ? { lot_id: choice.lotId }
        : { lot_no: choice.lotNo.trim() || null, expiry_date: choice.expiry };
    sendScan({ ...prompt.scan, ...lot });
    setPrompt(null);
  }

  function setCount(line: StocktakeLine, v: number | null) {
    setSent((m) => ({ ...m, [line.id]: v }));
    void enqueue(() => api.patch<Stocktake>(`${base}/lines/${line.id}`, { counted_qty_milli: v }))
      .catch(report)
      .finally(() =>
        setSent((m) => {
          const rest = { ...m };
          delete rest[line.id];
          return rest;
        }),
      );
  }

  function removeLine(lineId: string) {
    void enqueue(() => api.del<Stocktake>(`${base}/lines/${lineId}`)).catch(report);
  }

  async function finish(action: 'balance' | 'cancel') {
    setConfirm(null);
    setError(null);
    try {
      await queue.current;
      const done = await api.post<Stocktake>(`${base}/${action}`);
      qc.setQueryData(key, done);
      void qc.invalidateQueries({ queryKey: ['stocktakes'] });
      if (action === 'balance') invalidateInventory(qc);
      toast.success(action === 'balance' ? t.balanced : t.cancelled);
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  const onShortcut = useEffectEvent((e: globalThis.KeyboardEvent) => {
    if (!counting || prompt !== null || confirm !== null) return;
    if (e.key === 'F2') {
      e.preventDefault();
      pickerRef.current?.focus();
    }
  });
  useEffect(() => {
    const h = (e: globalThis.KeyboardEvent) => onShortcut(e);
    window.addEventListener('keydown', h);
    return () => window.removeEventListener('keydown', h);
  }, []);

  if (st.isPending) return <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>;
  if (!s) return <p className="p-4 text-red-600">{errorMessage(st.error)}</p>;

  const lines = s.lines;
  const countedCount = lines.filter((l) => l.counted_qty_milli != null).length;
  const filters: Filter[] = canBalance
    ? ['all', 'uncounted', 'counted', 'diff']
    : ['all', 'uncounted', 'counted'];
  const shown = lines.filter((l) => matchesFilter(l, filter));
  const busy = prompt !== null || confirm !== null;
  const th = 'px-2 py-2 text-left font-medium text-slate-600';

  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <Link
          to="/stocktakes"
          aria-label={t.back}
          title={t.back}
          className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
        >
          <ArrowLeft size={16} />
        </Link>
        <h1 className="text-lg font-semibold">{t.title(s.code)}</h1>
        <StocktakeStatusBadge status={s.status} />
        <span className="text-slate-500">
          {t.createdBy(s.created_by_name ?? '', formatDate(s.created_at))}
        </span>
        {s.scope_note && <span className="text-slate-500">· {s.scope_note}</span>}
        <span className="mr-auto text-slate-500">{t.summary(countedCount, lines.length)}</span>
        {counting && canBalance && (
          <>
            <button
              type="button"
              onClick={() => setConfirm('cancel')}
              className={`${btnSecondary} text-red-600`}
            >
              {t.cancel}
            </button>
            <button
              type="button"
              disabled={writeLocked}
              onClick={() => {
                setError(null);
                setConfirm('balance');
              }}
              className={btnPrimary}
            >
              {t.balance}
            </button>
          </>
        )}
      </div>

      {counting ? (
        <div className="flex flex-wrap items-end gap-3">
          <ProductPicker
            mode="stocktake"
            onPick={(hit) => void handlePick(hit)}
            onScan={(c) => void handleCode(c)}
            disabled={busy || writeLocked}
            inputRef={pickerRef}
            className="w-[26rem]"
          />
          <input
            aria-label={t.codeInput}
            placeholder={t.codePlaceholder}
            value={code}
            disabled={busy || writeLocked}
            onChange={(e) => setCode(e.target.value)}
            onKeyDown={(e) => {
              // Máy quét đã xử lý Enter này.
              if (e.key !== 'Enter' || e.nativeEvent.defaultPrevented) return;
              e.preventDefault();
              const c = code;
              setCode('');
              void handleCode(c);
            }}
            className={`${inputCls} w-56 font-mono`}
          />
          <label className="flex items-center gap-2" title={t.perScanHint}>
            <span className="text-slate-600">{t.perScan}</span>
            <MilliInput
              aria-label={t.perScan}
              value={perScan}
              invalid={perScan <= 0}
              onChange={setPerScan}
              className="w-20"
            />
          </label>
          <span className="py-1.5 text-slate-400">{t.shortcuts}</span>
        </div>
      ) : (
        <p className="text-slate-500">
          {s.status === 'balanced' ? t.readOnlyBalanced : t.readOnlyCancelled}
        </p>
      )}

      <div role="group" aria-label={t.filterLabel} className="flex gap-1">
        {filters.map((k) => (
          <button
            key={k}
            type="button"
            aria-pressed={filter === k}
            onClick={() => setFilter(k)}
            className={`rounded px-3 py-1 ${
              filter === k ? 'bg-blue-600 text-white' : 'bg-white text-slate-600 hover:bg-slate-100'
            }`}
          >
            {t.filter[k]}
          </button>
        ))}
      </div>

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 z-10 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-10`}>#</th>
              <th className={th}>{t.product}</th>
              <th className={`${th} w-64`}>{t.lot}</th>
              <th className={`${th} w-40 text-right`}>{t.counted}</th>
              <th className={`${th} w-40`}>{t.countedAt}</th>
              {canBalance && <th className={`${th} w-32 text-right`}>{t.system}</th>}
              {canBalance && <th className={`${th} w-32 text-right`}>{t.diff}</th>}
              {counting && <th className="w-10" />}
            </tr>
          </thead>
          <tbody>
            {shown.map((l, i) => {
              const counted = l.id in sent ? (sent[l.id] ?? null) : (l.counted_qty_milli ?? null);
              const diff = l.diff_milli ?? 0;
              return (
                <tr
                  key={l.id}
                  className={`border-b border-slate-100 ${counted == null ? 'text-slate-500' : ''}`}
                >
                  <td className="px-2 py-1.5 text-slate-500">{i + 1}</td>
                  <td className="px-2 py-1.5">
                    <div>{l.name}</div>
                    <div className="font-mono text-xs text-slate-500">{l.sku}</div>
                  </td>
                  <td className="px-2 py-1.5">{lotLabel(l)}</td>
                  <td className="px-2 py-1.5 text-right">
                    {counting ? (
                      <div className="flex items-center gap-2">
                        <CountInput
                          value={counted}
                          disabled={writeLocked}
                          onCommit={(v) => setCount(l, v)}
                        />
                        <span className="w-10 shrink-0 text-left text-slate-500">
                          {l.base_unit}
                        </span>
                      </div>
                    ) : counted == null ? (
                      t.notCounted
                    ) : (
                      formatQty(counted, l.base_unit)
                    )}
                  </td>
                  <td className="px-2 py-1.5 text-slate-500">
                    {l.counted_at ? formatDateTime(l.counted_at) : ''}
                  </td>
                  {canBalance && (
                    <td className="px-2 py-1.5 text-right">
                      {l.system_qty_milli == null ? '' : formatQty(l.system_qty_milli, l.base_unit)}
                    </td>
                  )}
                  {canBalance && (
                    <td className="px-2 py-1.5 text-right">
                      {l.counted_qty_milli != null && l.diff_milli != null && (
                        <span
                          className={
                            diff < 0
                              ? 'font-medium text-red-600'
                              : diff > 0
                                ? 'font-medium text-emerald-600'
                                : 'text-slate-400'
                          }
                        >
                          {`${diff > 0 ? '+' : ''}${formatQty(diff, l.base_unit)}`}
                        </span>
                      )}
                    </td>
                  )}
                  {counting && (
                    <td className="px-1 py-1.5 text-right">
                      <button
                        type="button"
                        aria-label={t.removeLine}
                        title={t.removeLine}
                        onClick={() => removeLine(l.id)}
                        className="rounded p-1.5 text-red-600 hover:bg-red-50"
                      >
                        <Trash2 size={14} />
                      </button>
                    </td>
                  )}
                </tr>
              );
            })}
          </tbody>
        </table>
        {lines.length === 0 && <p className="p-4 text-slate-500">{t.noLines}</p>}
        {lines.length > 0 && shown.length === 0 && (
          <p className="p-4 text-slate-500">{t.noMatch}</p>
        )}
      </div>

      {error && (
        <p role="alert" className="text-red-600">
          {error}
        </p>
      )}

      {prompt && (
        <LotDialog
          product={prompt.product}
          initial={prompt.initial}
          showQty={canBalance}
          onConfirm={confirmLot}
          onClose={() => setPrompt(null)}
        />
      )}
      <ConfirmDialog
        open={confirm === 'balance'}
        title={t.balanceConfirm(s.code)}
        body={t.balanceBody(diffLineCount(lines), countedCount)}
        confirmLabel={t.balance}
        onConfirm={() => void finish('balance')}
        onCancel={() => setConfirm(null)}
      />
      <ConfirmDialog
        open={confirm === 'cancel'}
        title={t.cancelConfirm(s.code)}
        body={t.cancelBody}
        confirmLabel={t.cancel}
        cancelLabel={t.keep}
        danger
        onConfirm={() => void finish('cancel')}
        onCancel={() => setConfirm(null)}
      />
    </div>
  );
}

export function StocktakePage() {
  const { id = '' } = useParams();
  return (
    <RequirePermission perm="stocktake.count">
      <StocktakeContent key={id} id={id} />
    </RequirePermission>
  );
}
