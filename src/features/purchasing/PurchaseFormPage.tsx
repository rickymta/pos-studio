import { useQueries, useQuery, useQueryClient } from '@tanstack/react-query';
import { ArrowLeft, Barcode, Eye, Printer, Trash2, Undo2 } from 'lucide-react';
import { useEffect, useEffectEvent, useRef, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { MilliInput, MoneyInput } from '@/components/NumberInputs';
import { ProductPicker } from '@/components/ProductPicker';
import type { PickHit } from '@/components/ProductPicker';
import { PrintPreviewDialog } from '@/components/print/PrintPreviewDialog';
import { A4_PAGE_CSS, printDocument } from '@/components/print/PrintRoot';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import type { Product, SupplierPage } from '@/features/catalog/productModel';
import { printErrorMessage } from '@/features/pos/printing';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateInventory } from '@/lib/api/invalidate';
import type { components } from '@/lib/api/schema';
import { formatDate, formatQty, formatVnd } from '@/lib/format';
import { canPrintPage } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { baseQtyMilli, formatDay, lineTotal, missingExpiry, orderTotals } from './purchaseModel';
import type {
  PayMethod,
  Purchase,
  PurchaseLine,
  UpdatePurchase,
  UpdatePurchaseLine,
} from './purchaseModel';
import { StatusBadge } from './PurchaseListPage';
import { PurchasePrintSheet } from './PurchasePrintSheet';

type StoreInfo = components['schemas']['StoreInfoDto'];

const t = vi.purchasing.form;
const SAVE_DELAY_MS = 400;

type LinePatch = Omit<UpdatePurchaseLine, 'unit_id' | 'qty_milli' | 'unit_price' | 'discount'> & {
  unit_id?: string;
  qty_milli?: number;
  unit_price?: number;
  discount?: number;
};
type HeaderPatch = Pick<UpdatePurchase, 'note'> & { discount?: number; paid?: number };
interface Pending {
  lines: Record<string, LinePatch>;
  header: HeaderPatch;
  /** Đã gửi, chờ phản hồi: vẫn hiện đè lên dữ liệu cũ để ô không nháy về giá trị trước. */
  sentLines: Record<string, LinePatch>;
  sentHeader: HeaderPatch;
}

const EMPTY: Pending = { lines: {}, header: {}, sentLines: {}, sentHeader: {} };

function without<T>(rec: Record<string, T>, k: string): Record<string, T> {
  const rest = { ...rec };
  delete rest[k];
  return rest;
}

/** Dòng như đang hiện trên màn hình: dữ liệu máy chính + các ô vừa sửa chưa lưu. */
interface LineView {
  line: PurchaseLine;
  unitId: string;
  factor: number;
  qty: number;
  price: number;
  discount: number;
  lotNo: string;
  expiry: string;
  total: number;
  qtyError?: string;
  missingExpiry: boolean;
}

function qtyError(qty: number, factor: number): string | undefined {
  if (qty <= 0) return t.errors.qtyPositive;
  if (baseQtyMilli(qty, factor) === null) return t.errors.qtyNotDivisible;
  return undefined;
}

function viewOf(line: PurchaseLine, p: LinePatch | undefined, product?: Product): LineView {
  const unitId = p?.unit_id ?? line.unit_id;
  const unit = product?.units.find((u) => u.id === unitId);
  const unitChanged = unitId !== line.unit_id;
  const factor = unit?.factor_milli ?? line.factor_milli;
  const qty = p?.qty_milli ?? line.qty_milli;
  // Đổi đơn vị mà không đặt giá: máy chính lấy giá nhập gần nhất của đơn vị mới.
  const price =
    p?.unit_price ?? (unitChanged ? (unit?.last_purchase_price ?? 0) : (line.unit_price ?? 0));
  const discount = p?.discount ?? line.discount ?? 0;
  const lotNo = (p && 'lot_no' in p ? p.lot_no : line.lot_no) ?? '';
  const expiry = (p && 'expiry_date' in p ? p.expiry_date : line.expiry_date) ?? '';
  return {
    line,
    unitId,
    factor,
    qty,
    price,
    discount,
    lotNo,
    expiry,
    total: lineTotal(qty, price, discount),
    qtyError: qtyError(qty, factor),
    missingExpiry: missingExpiry({ track_lot: line.track_lot, expiry_date: expiry }),
  };
}

function PurchaseFormContent({ id }: { id: string }) {
  const api = useApi();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const canViewCost = useSession((s) => s.can('product.view_cost'));
  const canEditCost = useSession((s) => s.can('purchase.edit_cost'));
  const canComplete = useSession((s) => s.can('purchase.complete'));
  const canReturn = useSession((s) => s.can('purchase.return'));
  const canLabels = useSession((s) => s.can('product.view'));
  const key = ['purchase', id];
  const base = `/api/v1/purchases/${id}`;

  const order = useQuery({ queryKey: key, queryFn: () => api.get<Purchase>(base) });
  const o = order.data;
  const isDraft = o?.status === 'draft';

  const productIds = [...new Set((o?.lines ?? []).map((l) => l.product_id))];
  const products = useQueries({
    queries: productIds.map((pid) => ({
      queryKey: ['product', pid],
      queryFn: () => api.get<Product>(`/api/v1/products/${pid}`),
      enabled: isDraft,
    })),
  });
  const productById = new Map<string, Product>();
  for (const p of products) if (p.data) productById.set(p.data.id, p.data);

  const suppliers = useQuery({
    queryKey: ['suppliers', { picker: true }],
    queryFn: () => api.get<SupplierPage>('/api/v1/suppliers', { limit: 200 }),
    enabled: isDraft,
    retry: false,
  });

  // ===== Lưu tự động: các ô vừa sửa nằm trong `pending`, gửi sau 400 ms không sửa thêm. =====
  const pendingRef = useRef<Pending>(EMPTY);
  const [pending, setPendingState] = useState<Pending>(EMPTY);
  const timers = useRef(new Map<string, ReturnType<typeof setTimeout>>());
  const queue = useRef<Promise<void>>(Promise.resolve());
  const [inflight, setInflight] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<'complete' | 'cancel' | null>(null);
  const [printBusy, setPrintBusy] = useState(false);
  const [previewing, setPreviewing] = useState(false);
  const [previewStore, setPreviewStore] = useState<StoreInfo | null>(null);
  const writeLocked = useWriteLock();
  const pickerRef = useRef<HTMLInputElement>(null);

  function setPending(next: Pending) {
    pendingRef.current = next;
    setPendingState(next);
  }

  /** Gửi tuần tự để phản hồi về đúng thứ tự (mỗi phản hồi là cả phiếu). */
  function enqueue(run: () => Promise<Purchase>): Promise<void> {
    const job = queue.current.then(async () => {
      setInflight((n) => n + 1);
      try {
        qc.setQueryData(key, await run());
      } finally {
        setInflight((n) => n - 1);
      }
    });
    queue.current = job.catch(() => {});
    return job;
  }

  function report(e: unknown) {
    toast.error(errorMessage(e));
    void qc.invalidateQueries({ queryKey: key });
  }

  function sendLine(lineId: string): Promise<void> {
    clearTimeout(timers.current.get(lineId));
    timers.current.delete(lineId);
    const cur = pendingRef.current;
    const patch = cur.lines[lineId];
    if (!patch) return Promise.resolve();
    const sent = { ...cur.sentLines[lineId], ...patch };
    setPending({
      ...cur,
      lines: without(cur.lines, lineId),
      sentLines: { ...cur.sentLines, [lineId]: sent },
    });
    return enqueue(() => api.patch<Purchase>(`${base}/lines/${lineId}`, patch)).finally(() => {
      const now = pendingRef.current;
      if (now.sentLines[lineId] === sent)
        setPending({ ...now, sentLines: without(now.sentLines, lineId) });
    });
  }

  function sendHeader(): Promise<void> {
    clearTimeout(timers.current.get('header'));
    timers.current.delete('header');
    const cur = pendingRef.current;
    const patch = cur.header;
    if (Object.keys(patch).length === 0) return Promise.resolve();
    const sent = { ...cur.sentHeader, ...patch };
    setPending({ ...cur, header: {}, sentHeader: sent });
    return enqueue(() => api.patch<Purchase>(base, patch)).finally(() => {
      const now = pendingRef.current;
      if (now.sentHeader === sent) setPending({ ...now, sentHeader: {} });
    });
  }

  function schedule(k: string, send: () => void, valid: boolean) {
    clearTimeout(timers.current.get(k));
    timers.current.delete(k);
    if (valid) timers.current.set(k, setTimeout(send, SAVE_DELAY_MS));
  }

  /** Gửi ngay mọi thay đổi hợp lệ còn chờ; trả về khi máy chính đã nhận hết. */
  async function flushAll() {
    const jobs = [...timers.current.keys()].map((k) =>
      k === 'header' ? sendHeader() : sendLine(k),
    );
    const failed = (await Promise.allSettled(jobs)).find((r) => r.status === 'rejected');
    if (failed) {
      void qc.invalidateQueries({ queryKey: key });
      throw failed.reason;
    }
    await queue.current;
  }

  const flushRef = useRef(flushAll);
  useEffect(() => {
    flushRef.current = flushAll;
  });
  // Rời trang khi còn thay đổi chưa gửi: gửi nốt.
  useEffect(() => () => void flushRef.current().catch(() => {}), []);

  const overlay = (lineId: string): LinePatch | undefined => {
    const sent = pending.sentLines[lineId];
    const p = pending.lines[lineId];
    return sent || p ? { ...sent, ...p } : undefined;
  };
  const views = (o?.lines ?? []).map((l) =>
    viewOf(l, overlay(l.id), productById.get(l.product_id)),
  );
  const head = { ...pending.sentHeader, ...pending.header };
  const headerDiscount = head.discount ?? o?.discount ?? 0;
  const headerPaid = head.paid ?? o?.paid ?? 0;
  const note = head.note ?? o?.note ?? '';
  const totals = orderTotals(
    views.map((v) => ({ line_total: v.total })),
    headerDiscount,
    headerPaid,
  );
  const discountInvalid = headerDiscount > totals.subtotal;
  const paidInvalid = headerPaid > totals.total;

  function editLine(v: LineView, change: LinePatch) {
    const cur = pendingRef.current;
    const sent = cur.sentLines[v.line.id];
    const next: LinePatch = { ...cur.lines[v.line.id], ...change };
    if ('unit_id' in change) {
      // Đổi đơn vị thì bỏ giá đang gõ: giá theo đơn vị mới (giá nhập gần nhất).
      delete next.unit_price;
      if (change.unit_id === v.line.unit_id && !sent?.unit_id) delete next.unit_id;
    }
    setPending({ ...cur, lines: { ...cur.lines, [v.line.id]: next } });
    const after = viewOf(v.line, { ...sent, ...next }, productById.get(v.line.product_id));
    schedule(v.line.id, () => void sendLine(v.line.id).catch(report), after.qtyError === undefined);
  }

  function editHeader(change: HeaderPatch) {
    const cur = pendingRef.current;
    const next = { ...cur.header, ...change };
    setPending({ ...cur, header: next });
    const merged = { ...cur.sentHeader, ...next };
    const t2 = orderTotals(
      views.map((v) => ({ line_total: v.total })),
      merged.discount ?? o?.discount ?? 0,
      merged.paid ?? o?.paid ?? 0,
    );
    const valid = t2.total >= 0 && t2.debt >= 0;
    schedule('header', () => void sendHeader().catch(report), valid);
  }

  /** Đổi NCC / phương thức trả: hiện ngay rồi gửi. */
  function patchNow(body: Pick<Purchase, 'supplier_id'> | Pick<Purchase, 'paid_method'>) {
    qc.setQueryData<Purchase>(key, (old) => old && { ...old, ...body });
    void enqueue(() => api.patch<Purchase>(base, body)).catch(report);
  }

  function addPicked(hit: PickHit) {
    void enqueue(() =>
      api.post<Purchase>(`${base}/lines`, {
        product_id: hit.product_id,
        unit_id: hit.unit_id ?? null,
        qty_milli: 1000,
      }),
    ).catch(report);
  }

  function addScanned(code: string) {
    void enqueue(() =>
      api.post<Purchase>(`${base}/scans`, { barcode: code, qty_milli: 1000 }),
    ).catch((e) => {
      if (e instanceof ApiError && e.code === 'NOT_FOUND')
        toast.error(vi.productPicker.barcodeNotFound(code));
      else report(e);
    });
  }

  function removeLine(lineId: string) {
    clearTimeout(timers.current.get(lineId));
    timers.current.delete(lineId);
    setPending({ ...pendingRef.current, lines: without(pendingRef.current.lines, lineId) });
    void enqueue(() => api.del<Purchase>(`${base}/lines/${lineId}`)).catch(report);
  }

  function validateForComplete(): string | null {
    if (views.length === 0) return t.errors.noLines;
    const bad = views.find((v) => v.qtyError);
    if (bad?.qtyError) return bad.qtyError;
    if (views.some((v) => v.missingExpiry)) return t.errors.missingExpiry;
    if (discountInvalid) return t.errors.discountTooLarge;
    if (paidInvalid) return t.errors.paidTooLarge;
    if (totals.debt > 0 && !o?.supplier_id) return t.errors.needSupplier;
    return null;
  }

  function requestComplete() {
    if (writeLocked) return;
    const err = validateForComplete();
    setError(err);
    if (!err) setConfirm('complete');
  }

  async function complete() {
    setConfirm(null);
    try {
      await flushAll();
      const done = await api.post<Purchase>(`${base}/complete`);
      qc.setQueryData(key, done);
      invalidateInventory(qc);
      toast.success(t.completed);
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  async function cancelOrder() {
    setConfirm(null);
    try {
      await flushAll();
      const done = await api.post<Purchase>(`${base}/cancel`);
      qc.setQueryData(key, done);
      invalidateInventory(qc);
      toast.success(t.cancelled);
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  const showComplete = isDraft && canComplete && canViewCost;
  const onShortcut = useEffectEvent((e: KeyboardEvent) => {
    if (!isDraft || confirm !== null) return;
    if (e.key === 'F2') {
      e.preventDefault();
      pickerRef.current?.focus();
    } else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && showComplete) {
      e.preventDefault();
      requestComplete();
    }
  });
  useEffect(() => {
    const h = (e: KeyboardEvent) => onShortcut(e);
    window.addEventListener('keydown', h);
    return () => window.removeEventListener('keydown', h);
  }, []);

  if (order.isPending) return <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>;
  if (!o) return <p className="p-4 text-red-600">{errorMessage(order.error)}</p>;

  const hasLot = o.lines.some((l) => l.track_lot);
  const saving =
    inflight > 0 || Object.keys(pending.lines).length > 0 || Object.keys(pending.header).length > 0;
  const supplierItems = suppliers.data?.items ?? [];
  const supplierOptions =
    o.supplier_id && !supplierItems.some((s) => s.id === o.supplier_id)
      ? [{ id: o.supplier_id, name: o.supplier_name ?? o.supplier_id }, ...supplierItems]
      : supplierItems;
  const th = 'px-2 py-2 text-left font-medium text-slate-600';

  /** Thông tin cửa hàng cho đầu phiếu in (mọi người đăng nhập đều đọc được). */
  function storeInfo(): Promise<StoreInfo | null> {
    return qc
      .fetchQuery({
        queryKey: ['store-settings'],
        queryFn: () => api.get<StoreInfo>('/api/v1/settings/store'),
        staleTime: 60_000,
      })
      .catch(() => null);
  }

  async function printSheet() {
    if (!o) return;
    setPrintBusy(true);
    try {
      const store = await storeInfo();
      await printDocument({
        pageCss: A4_PAGE_CSS,
        render: () => <PurchasePrintSheet order={o} store={store} />,
      });
    } catch (e) {
      toast.error(vi.print.printFailed(printErrorMessage(e)));
    } finally {
      setPrintBusy(false);
    }
  }

  async function openPreview() {
    setPrintBusy(true);
    try {
      setPreviewStore(await storeInfo());
      setPreviewing(true);
    } finally {
      setPrintBusy(false);
    }
  }

  function goReturn() {
    if (!o) return;
    const qs = new URLSearchParams();
    if (o.supplier_id) qs.set('supplier', o.supplier_id);
    qs.set('order', o.id);
    void navigate(`/purchase-returns/new?${qs.toString()}`);
  }

  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <Link
          to="/purchases"
          aria-label={t.back}
          title={t.back}
          className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
        >
          <ArrowLeft size={16} />
        </Link>
        <h1 className="text-lg font-semibold">{t.title(o.code)}</h1>
        <StatusBadge status={o.status} />
        <span className="text-slate-500">
          {t.createdBy(o.created_by_name ?? '', formatDate(o.created_at))}
        </span>
        <span className="mr-auto text-slate-400">{isDraft && (saving ? t.saving : t.saved)}</span>
        {canPrintPage() && (
          <button
            type="button"
            disabled={printBusy || saving}
            onClick={() => void printSheet()}
            className={`${btnSecondary} inline-flex items-center gap-1`}
          >
            <Printer size={14} />
            {printBusy ? vi.print.printing : vi.purchasing.print.button}
          </button>
        )}
        <button
          type="button"
          disabled={printBusy || saving}
          onClick={() => void openPreview()}
          className={`${btnSecondary} inline-flex items-center gap-1`}
        >
          <Eye size={14} />
          {vi.purchasing.print.preview}
        </button>
        {o.status === 'completed' && canLabels && (
          <button
            type="button"
            onClick={() => void navigate(`/labels?purchase=${encodeURIComponent(o.id)}`)}
            className={`${btnSecondary} inline-flex items-center gap-1`}
          >
            <Barcode size={14} />
            {vi.labels.printLabels}
          </button>
        )}
        {o.status === 'completed' && canReturn && (
          <button
            type="button"
            onClick={goReturn}
            className={`${btnSecondary} inline-flex items-center gap-1`}
          >
            <Undo2 size={14} />
            {t.returnGoods}
          </button>
        )}
        {o.status !== 'cancelled' && canComplete && (
          <button
            type="button"
            onClick={() => {
              setError(null);
              setConfirm('cancel');
            }}
            className={`${btnSecondary} text-red-600`}
          >
            {t.cancelOrder}
          </button>
        )}
      </div>

      <div className="flex flex-wrap items-end gap-3">
        <label className="block w-72">
          <span className="mb-1 block text-slate-600">{t.supplier}</span>
          {isDraft ? (
            <select
              value={o.supplier_id ?? ''}
              onChange={(e) => patchNow({ supplier_id: e.target.value || null })}
              className={inputCls}
            >
              <option value="">{t.noSupplier}</option>
              {supplierOptions.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
          ) : (
            <span className="block py-1.5 font-medium">{o.supplier_name ?? '—'}</span>
          )}
        </label>
        {isDraft ? (
          <ProductPicker
            mode="purchase"
            onPick={addPicked}
            onScan={addScanned}
            disabled={confirm !== null || writeLocked}
            inputRef={pickerRef}
            className="w-[28rem]"
          />
        ) : (
          <p className="py-1.5 text-slate-500">
            {o.status === 'completed' ? t.readOnlyCompleted : t.readOnlyCancelled}
          </p>
        )}
        {isDraft && <span className="py-1.5 text-slate-400">{t.shortcuts}</span>}
      </div>

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 z-10 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-10`}>#</th>
              <th className={th}>{t.product}</th>
              <th className={`${th} w-32`}>{t.unit}</th>
              <th className={`${th} w-28 text-right`}>{t.qty}</th>
              {canViewCost && <th className={`${th} w-36 text-right`}>{t.unitPrice}</th>}
              {canViewCost && <th className={`${th} w-32 text-right`}>{t.discount}</th>}
              {canViewCost && <th className={`${th} w-36 text-right`}>{t.lineTotal}</th>}
              {hasLot && <th className={`${th} w-32`}>{t.lotNo}</th>}
              {hasLot && <th className={`${th} w-40`}>{t.expiry}</th>}
              {isDraft && <th className="w-10" />}
            </tr>
          </thead>
          <tbody>
            {views.map((v, i) => {
              const l = v.line;
              const product = productById.get(l.product_id);
              const units = (product?.units ?? []).filter(
                (u) => u.for_purchase || u.id === v.unitId,
              );
              return (
                <tr
                  key={l.id}
                  data-invalid={v.missingExpiry ? 'true' : undefined}
                  className={`border-b border-slate-100 ${v.missingExpiry ? 'bg-red-50' : ''}`}
                >
                  <td className="px-2 py-1.5 text-slate-500">{i + 1}</td>
                  <td className="px-2 py-1.5">
                    <div>{l.product_name}</div>
                    <div className="font-mono text-xs text-slate-500">{l.sku}</div>
                  </td>
                  <td className="px-2 py-1.5">
                    {isDraft ? (
                      <select
                        aria-label={t.unit}
                        value={v.unitId}
                        onChange={(e) => editLine(v, { unit_id: e.target.value })}
                        className={inputCls}
                      >
                        {units.length === 0 && <option value={l.unit_id}>{l.unit_name}</option>}
                        {units.map((u) => (
                          <option key={u.id} value={u.id}>
                            {u.name}
                          </option>
                        ))}
                      </select>
                    ) : (
                      l.unit_name
                    )}
                  </td>
                  <td className="px-2 py-1.5 text-right">
                    {isDraft ? (
                      <MilliInput
                        aria-label={t.qty}
                        value={v.qty}
                        invalid={v.qtyError !== undefined}
                        title={v.qtyError}
                        onChange={(n) => editLine(v, { qty_milli: n })}
                      />
                    ) : (
                      formatQty(l.qty_milli, '').trim()
                    )}
                  </td>
                  {canViewCost && (
                    <td className="px-2 py-1.5 text-right">
                      {isDraft ? (
                        <MoneyInput
                          aria-label={t.unitPrice}
                          value={v.price}
                          disabled={!canEditCost}
                          onChange={(n) => editLine(v, { unit_price: n })}
                        />
                      ) : (
                        formatVnd(l.unit_price ?? 0)
                      )}
                    </td>
                  )}
                  {canViewCost && (
                    <td className="px-2 py-1.5 text-right">
                      {isDraft ? (
                        <MoneyInput
                          aria-label={t.discount}
                          value={v.discount}
                          disabled={!canEditCost}
                          invalid={v.total < 0}
                          onChange={(n) => editLine(v, { discount: n })}
                        />
                      ) : (
                        formatVnd(l.discount ?? 0)
                      )}
                    </td>
                  )}
                  {canViewCost && (
                    <td className="px-2 py-1.5 text-right font-medium">{formatVnd(v.total)}</td>
                  )}
                  {hasLot && (
                    <td className="px-2 py-1.5">
                      {l.track_lot &&
                        (isDraft ? (
                          <input
                            aria-label={t.lotNo}
                            value={v.lotNo}
                            maxLength={50}
                            onChange={(e) => editLine(v, { lot_no: e.target.value || null })}
                            className={inputCls}
                          />
                        ) : (
                          v.lotNo
                        ))}
                    </td>
                  )}
                  {hasLot && (
                    <td className="px-2 py-1.5">
                      {l.track_lot &&
                        (isDraft ? (
                          <input
                            type="date"
                            aria-label={t.expiry}
                            aria-invalid={v.missingExpiry}
                            value={v.expiry}
                            onChange={(e) => editLine(v, { expiry_date: e.target.value || null })}
                            className={`${inputCls} ${v.missingExpiry ? inputErrCls : ''}`}
                          />
                        ) : (
                          v.expiry && formatDay(v.expiry)
                        ))}
                    </td>
                  )}
                  {isDraft && (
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
        {views.length === 0 && <p className="p-4 text-slate-500">{t.noLines}</p>}
      </div>

      <div className="flex flex-wrap items-end gap-4 rounded-lg bg-white p-3 shadow-sm">
        <label className="block min-w-64 flex-1">
          <span className="mb-1 block text-slate-600">{t.note}</span>
          {isDraft ? (
            <input
              value={note}
              onChange={(e) => editHeader({ note: e.target.value })}
              className={inputCls}
            />
          ) : (
            <span className="block py-1.5">{o.note || '—'}</span>
          )}
        </label>
        {canViewCost && (
          <>
            <Amount label={t.subtotal} value={totals.subtotal} />
            <label className="block w-36">
              <span className="mb-1 block text-slate-600">{t.orderDiscount}</span>
              {isDraft ? (
                <MoneyInput
                  aria-label={t.orderDiscount}
                  value={headerDiscount}
                  invalid={discountInvalid}
                  title={discountInvalid ? t.errors.discountTooLarge : undefined}
                  onChange={(n) => editHeader({ discount: n })}
                />
              ) : (
                <span className="block py-1.5 text-right">{formatVnd(headerDiscount)}</span>
              )}
            </label>
            <Amount label={t.total} value={totals.total} strong />
            <label className="block w-36">
              <span className="mb-1 block text-slate-600">{t.paid}</span>
              {isDraft ? (
                <MoneyInput
                  aria-label={t.paid}
                  value={headerPaid}
                  invalid={paidInvalid}
                  title={paidInvalid ? t.errors.paidTooLarge : undefined}
                  onChange={(n) => editHeader({ paid: n })}
                />
              ) : (
                <span className="block py-1.5 text-right">{formatVnd(headerPaid)}</span>
              )}
            </label>
            <label className="block w-36">
              <span className="mb-1 block text-slate-600">{t.paidMethod}</span>
              {isDraft ? (
                <select
                  value={o.paid_method}
                  onChange={(e) => patchNow({ paid_method: e.target.value as PayMethod })}
                  className={inputCls}
                >
                  {(['cash', 'transfer'] as const).map((m) => (
                    <option key={m} value={m}>
                      {vi.purchasing.payMethod[m]}
                    </option>
                  ))}
                </select>
              ) : (
                <span className="block py-1.5">{vi.purchasing.payMethod[o.paid_method]}</span>
              )}
            </label>
            <Amount label={t.debt} value={totals.debt} />
          </>
        )}
        {showComplete && (
          <button
            type="button"
            onClick={requestComplete}
            disabled={writeLocked}
            className={`${btnPrimary} py-2`}
          >
            {t.complete}
          </button>
        )}
        {error && (
          <p role="alert" className="w-full text-red-600">
            {error}
          </p>
        )}
      </div>

      <ConfirmDialog
        open={confirm === 'complete'}
        title={t.completeConfirm(o.code)}
        body={t.completeBody}
        confirmLabel={t.complete}
        onConfirm={() => void complete()}
        onCancel={() => setConfirm(null)}
      />
      <ConfirmDialog
        open={confirm === 'cancel'}
        title={t.cancelConfirm(o.code)}
        body={isDraft ? t.cancelDraftBody : t.cancelCompletedBody}
        confirmLabel={t.cancelOrder}
        cancelLabel={t.keepOrder}
        danger
        onConfirm={() => void cancelOrder()}
        onCancel={() => setConfirm(null)}
      />
      {previewing && (
        <PrintPreviewDialog
          name={vi.purchasing.print.sheetName}
          onClose={() => setPreviewing(false)}
          onPrint={() => void printSheet()}
          printing={printBusy}
        >
          <PurchasePrintSheet order={o} store={previewStore} />
        </PrintPreviewDialog>
      )}
    </div>
  );
}

function Amount({ label, value, strong }: { label: string; value: number; strong?: boolean }) {
  return (
    <div className="w-36">
      <span className="mb-1 block text-slate-600">{label}</span>
      <span className={`block py-1.5 text-right ${strong ? 'text-base font-semibold' : ''}`}>
        {formatVnd(value)}
      </span>
    </div>
  );
}

export function PurchaseFormPage() {
  const { id = '' } = useParams();
  return (
    <RequirePermission perm="purchase.create">
      <PurchaseFormContent key={id} id={id} />
    </RequirePermission>
  );
}
