import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useRef, useState } from 'react';
import { useParams } from 'react-router';
import { MobilePage } from '@/app/MobileLayout';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { WriteLockNote } from '@/components/ConnectionBanner';
import { BottomSheet } from '@/components/mobile/BottomSheet';
import type { ScanNext } from '@/components/mobile/CameraScanner';
import { QtyStepper } from '@/components/mobile/QtyStepper';
import { ScanBar } from '@/components/mobile/ScanBar';
import type { ScanSource } from '@/components/mobile/ScanBar';
import { ProductPicker } from '@/components/ProductPicker';
import type { PickHit } from '@/components/ProductPicker';
import type { BarcodeHit, Product } from '@/features/catalog/productModel';
import { fetchBarcode } from '@/features/mobile/lookup/lookupModel';
import { formatDay } from '@/features/purchasing/purchaseModel';
import { LotDialog } from '@/features/stocktake/LotDialog';
import type { LotChoice } from '@/features/stocktake/LotDialog';
import { StocktakeStatusBadge } from '@/features/stocktake/StocktakeListPage';
import { matchesFilter } from '@/features/stocktake/stocktakeModel';
import type {
  LineFilter,
  ScanStocktake,
  Stocktake,
  StocktakeLine,
} from '@/features/stocktake/stocktakeModel';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, errorMessage, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { sendWithRetry, WRITE_UNCERTAIN } from '@/lib/api/retryWrite';
import { formatQty, milliToText } from '@/lib/format';
import { createDeduper } from '@/lib/scanner/dedupe';
import { scanFeedback } from '@/lib/scanner/feedback';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

const t = vi.mobile.stocktake;
const f = vi.stocktake.form;
const label = 'mb-1 block text-slate-600';

type ScanBody = Omit<ScanStocktake, 'request_id'>;

/** Hàng / mã vừa quét, để báo kết quả ("Coca-Cola +1 lon (tổng 24 lon)"). */
interface ScanInfo {
  /** Mã vạch (chọn theo tên thì không có). */
  code: string | null;
  name: string;
  productId: string | null;
  /** Đơn vị của `qty_milli`. */
  unitName: string;
  source: ScanSource | 'picker';
}

/** Hàng theo lô đang chờ chọn lô trước khi gửi lần quét. */
interface LotPrompt {
  product: Product;
  scan: ScanBody;
  info: ScanInfo;
  /** Lô vừa đếm của hàng này, chọn sẵn. */
  initial?: LotChoice;
}

interface Flash {
  kind: 'ok' | 'error';
  text: string;
}

function lotLabel(l: StocktakeLine): string | null {
  if (!l.track_lot) return null;
  if (!l.lot_id && !l.expiry_date) return f.unknownLot;
  const parts = [l.lot_no || f.noLotNo];
  if (l.expiry_date) parts.push(`HSD ${formatDay(l.expiry_date)}`);
  if (!l.lot_id) parts.push(`(${f.newLotPending})`);
  return parts.join(' · ');
}

/** Dòng vừa được cộng sau một lần quét, để báo tổng số đếm. */
function findLine(st: Stocktake, body: ScanBody, productId: string | null) {
  if (body.lot_id) return st.lines.find((l) => l.lot_id === body.lot_id);
  if (!productId) return undefined;
  if (body.expiry_date) {
    return st.lines.find(
      (l) =>
        l.product_id === productId &&
        !l.lot_id &&
        l.expiry_date === body.expiry_date &&
        (l.lot_no ?? null) === (body.lot_no ?? null),
    );
  }
  return st.lines.find((l) => l.product_id === productId && !l.track_lot);
}

/** Đặt số đếm tuyệt đối của một dòng (PATCH) hoặc xoá dòng. */
function CountSheet({
  line,
  onSave,
  onRemove,
  onClose,
}: {
  line: StocktakeLine;
  onSave: (v: number) => Promise<unknown>;
  onRemove: () => Promise<unknown>;
  onClose: () => void;
}) {
  const locked = useWriteLock();
  const [qty, setQty] = useState(line.counted_qty_milli ?? 0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const lot = lotLabel(line);

  async function run(send: () => Promise<unknown>, done: string) {
    setBusy(true);
    setError(null);
    try {
      await send();
      toast.success(done);
      onClose();
    } catch (e) {
      setError(reasonMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <BottomSheet
      open
      onClose={onClose}
      title={t.editTitle}
      footer={
        <div className="flex w-full gap-2">
          <button
            type="button"
            onClick={() => setConfirmRemove(true)}
            disabled={busy || locked}
            className="min-h-12 rounded-lg border border-red-300 bg-white px-4 text-red-700 disabled:opacity-50"
          >
            {t.removeLine}
          </button>
          <button
            type="button"
            onClick={() => void run(() => onSave(qty), t.saved)}
            disabled={qty < 0 || busy || locked}
            className="min-h-12 flex-1 rounded-lg bg-blue-600 text-base font-medium text-white disabled:opacity-50"
          >
            {t.save}
          </button>
        </div>
      }
    >
      <div className="space-y-4">
        <div>
          <p className="text-base font-semibold break-words">{line.name}</p>
          <p className="font-mono text-xs text-slate-500">{line.sku}</p>
          {lot && <p className="text-slate-600">{lot}</p>}
        </div>
        <div>
          <span className={label}>{t.countLabel}</span>
          <QtyStepper
            label={t.countLabel}
            value={qty}
            min={0}
            unit={line.base_unit}
            invalid={qty < 0}
            onChange={setQty}
          />
          <p className="mt-1 text-xs text-slate-500">{t.countHint}</p>
        </div>
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
        <WriteLockNote />
      </div>
      <ConfirmDialog
        open={confirmRemove}
        title={t.removeTitle(line.name)}
        confirmLabel={t.removeLine}
        danger
        onConfirm={() => {
          setConfirmRemove(false);
          void run(onRemove, t.removed);
        }}
        onCancel={() => setConfirmRemove(false)}
      />
    </BottomSheet>
  );
}

function LineCard({ line, onOpen }: { line: StocktakeLine; onOpen?: () => void }) {
  const counted = line.counted_qty_milli ?? null;
  const lot = lotLabel(line);
  // Đếm mù (M2): máy chính bỏ hẳn tồn hệ thống / chênh lệch với người thiếu `stocktake.balance`,
  // nên chỉ hiện khi DTO có.
  const system = line.system_qty_milli ?? null;
  const diff = counted !== null ? (line.diff_milli ?? null) : null;
  const body = (
    <>
      <span className="min-w-0 flex-1">
        <span className="block font-medium break-words">{line.name}</span>
        {lot && <span className="block text-xs text-slate-500">{lot}</span>}
        {system !== null && (
          <span className="block text-xs text-slate-500">
            {t.system(formatQty(system, line.base_unit))}
            {diff !== null && diff !== 0 && (
              <span className={diff < 0 ? 'text-red-600' : 'text-emerald-600'}>
                {' · '}
                {t.diff(`${diff > 0 ? '+' : ''}${formatQty(diff, line.base_unit)}`)}
              </span>
            )}
          </span>
        )}
      </span>
      <span
        data-counted
        className={`shrink-0 text-base ${counted === null ? 'text-slate-400' : 'font-semibold'}`}
      >
        {counted === null ? t.notCounted : formatQty(counted, line.base_unit)}
      </span>
    </>
  );
  const cls = 'flex w-full items-start gap-3 rounded-xl bg-white p-3 text-left shadow-sm';
  return onOpen ? (
    <button type="button" onClick={onOpen} className={`${cls} active:bg-blue-50`}>
      {body}
    </button>
  ) : (
    <div className={cls}>{body}</div>
  );
}

function FlashCard({ flash }: { flash: Flash }) {
  return (
    <p
      role={flash.kind === 'error' ? 'alert' : 'status'}
      data-flash={flash.kind}
      className={`rounded-lg px-3 py-2 text-base font-medium ${
        flash.kind === 'ok' ? 'bg-emerald-50 text-emerald-800' : 'bg-red-50 text-red-700'
      }`}
    >
      {flash.text}
    </p>
  );
}

function StocktakeContent({ id }: { id: string }) {
  const api = useApi();
  const qc = useQueryClient();
  const locked = useWriteLock();
  const canBalance = useSession((s) => s.can('stocktake.balance'));
  const key = ['stocktake', id];
  const base = `/api/v1/stocktakes/${id}`;
  const st = useQuery({ queryKey: key, queryFn: () => api.get<Stocktake>(base) });
  const s = st.data;
  const counting = s?.status === 'counting';

  const [perScan, setPerScan] = useState(1000);
  const [filter, setFilter] = useState<LineFilter>('all');
  const [prompt, setPrompt] = useState<LotPrompt | null>(null);
  const [editId, setEditId] = useState<string | null>(null);
  const [camera, setCamera] = useState(false);
  const [flash, setFlash] = useState<Flash | null>(null);
  /** Chống trùng dùng chung giữa các lần mở camera (mở lại sau hộp chọn lô). */
  const [dedupe] = useState(() => createDeduper());
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  /** Lô vừa đếm theo từng hàng: chọn sẵn ở lần quét sau (như desktop). */
  const lastLot = useRef(new Map<string, LotChoice>());

  /** Gửi tuần tự để phản hồi (cả phiếu) về đúng thứ tự. */
  function enqueue(run: () => Promise<Stocktake>): Promise<Stocktake> {
    const job = queue.current.then(run).then((next) => {
      qc.setQueryData(key, next);
      return next;
    });
    queue.current = job.catch(() => {});
    return job;
  }

  function reload() {
    void qc.invalidateQueries({ queryKey: key });
  }

  function fail(text: string) {
    scanFeedback('error');
    setFlash({ kind: 'error', text });
  }

  /** Gửi một lần quét (cộng dồn) với `request_id`, gửi lại an toàn khi mạng chập chờn (RF2). */
  async function sendScan(body: ScanBody, info: ScanInfo): Promise<ScanNext> {
    try {
      const next = await enqueue(() =>
        sendWithRetry((rid) => api.post<Stocktake>(`${base}/scans`, { ...body, request_id: rid })),
      );
      // Camera đã rung / bíp khi đọc được mã.
      if (info.source !== 'camera') scanFeedback('ok');
      const line = findLine(next, body, info.productId);
      const qty = info.unitName
        ? formatQty(body.qty_milli ?? 1000, info.unitName)
        : milliToText(body.qty_milli ?? 1000);
      const total = line?.counted_qty_milli;
      setFlash({
        kind: 'ok',
        text: t.counted(info.name, qty, total == null ? null : formatQty(total, line!.base_unit)),
      });
      return 'continue';
    } catch (e) {
      if (e instanceof ApiError && e.code === WRITE_UNCERTAIN) {
        // Không tự gửi thêm: dừng quét, tải lại phiếu để người dùng xem số đếm.
        fail(t.uncertain(info.code ?? info.name));
        setCamera(false);
        reload();
        return 'stop';
      }
      if (e instanceof ApiError && e.code === 'NOT_FOUND' && body.barcode) {
        fail(t.notFound(body.barcode));
      } else {
        fail(reasonMessage(e));
        reload();
      }
      return 'continue';
    }
  }

  function fetchProduct(productId: string) {
    return qc.fetchQuery({
      queryKey: ['product', productId],
      queryFn: () => api.get<Product>(`/api/v1/products/${productId}`),
    });
  }

  function askLot(product: Product, scan: ScanBody, info: ScanInfo) {
    setPrompt({ product, scan, info, initial: lastLot.current.get(product.id) });
  }

  /** Mã từ camera, ô nhập tay hoặc máy quét: hàng theo lô thì dừng camera và hỏi lô. */
  async function onCode(raw: string, source: ScanSource): Promise<ScanNext> {
    const code = raw.trim();
    if (code === '' || !counting || locked || prompt || editId) return 'continue';
    if (perScan <= 0) {
      fail(f.errors.perScan);
      return 'continue';
    }
    const scan: ScanBody = { barcode: code, qty_milli: perScan };
    let hit: BarcodeHit;
    try {
      hit = await fetchBarcode(api, code, qc);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'NOT_FOUND') {
        fail(t.notFound(code));
        return 'continue';
      }
      // Không tra được (vd. thiếu quyền xem hàng): để máy chính tự xử lý mã.
      return sendScan(scan, { code, name: code, productId: null, unitName: '', source });
    }
    const info: ScanInfo = {
      code,
      name: hit.product_name,
      productId: hit.product_id,
      unitName: hit.unit_name,
      source,
    };
    let product: Product | undefined;
    try {
      product = await fetchProduct(hit.product_id);
    } catch {
      product = undefined;
    }
    if (product?.track_lot) {
      askLot(product, scan, info);
      return 'stop';
    }
    return sendScan(scan, info);
  }

  async function onPick(hit: PickHit) {
    if (!counting || locked) return;
    if (perScan <= 0) {
      fail(f.errors.perScan);
      return;
    }
    let product: Product;
    try {
      product = await fetchProduct(hit.product_id);
    } catch (e) {
      fail(errorMessage(e));
      return;
    }
    const unit = product.units.find((u) => u.id === hit.unit_id);
    const scan: ScanBody = {
      product_id: product.id,
      unit_id: hit.unit_id ?? null,
      qty_milli: perScan,
    };
    const info: ScanInfo = {
      code: null,
      name: product.name,
      productId: product.id,
      unitName: unit?.name ?? product.base_unit,
      source: 'picker',
    };
    if (product.track_lot) askLot(product, scan, info);
    else void sendScan(scan, info);
  }

  function confirmLot(choice: LotChoice) {
    const p = prompt;
    if (!p) return;
    lastLot.current.set(p.product.id, choice);
    setPrompt(null);
    const lot =
      choice.kind === 'existing'
        ? { lot_id: choice.lotId }
        : { lot_no: choice.lotNo.trim() || null, expiry_date: choice.expiry };
    void sendScan({ ...p.scan, ...lot }, p.info).then((next) => {
      if (p.info.source !== 'camera' || next !== 'continue') return;
      // Quét tiếp; mã vừa đếm còn trước camera thì không tính lại ngay (RF5).
      if (p.info.code) dedupe.arm(p.info.code);
      setCamera(true);
    });
  }

  if (st.isPending) {
    return (
      <MobilePage>
        <p className="text-slate-500">{vi.catalog.common.loading}</p>
      </MobilePage>
    );
  }
  if (!s) {
    return (
      <MobilePage>
        <p className="text-red-600">{errorMessage(st.error)}</p>
      </MobilePage>
    );
  }

  const lines = s.lines;
  const countedCount = lines.filter((l) => l.counted_qty_milli != null).length;
  // Lọc "Lệch" cần tồn hệ thống, chỉ người cân bằng được mới có (đếm mù).
  const filters: LineFilter[] = canBalance
    ? ['all', 'uncounted', 'counted', 'diff']
    : ['all', 'uncounted', 'counted'];
  const shown = lines.filter((l) => matchesFilter(l, filter));
  // Phiếu vừa được cân bằng / huỷ ở máy khác (`stocktake.changed`): đóng mọi thẻ đang mở.
  const openPrompt = counting ? prompt : null;
  const editLine = counting && editId ? lines.find((l) => l.id === editId) : undefined;
  const disabled = !counting || locked || openPrompt !== null || editLine !== undefined;

  return (
    <MobilePage
      bottom={
        counting ? (
          <ScanBar
            continuous
            disabled={disabled}
            hint={t.scanHint}
            camera={camera}
            onCameraChange={setCamera}
            dedupe={dedupe}
            overlay={flash ? <FlashCard flash={flash} /> : undefined}
            onCode={onCode}
          />
        ) : undefined
      }
    >
      <div className="space-y-3">
        <section className="rounded-xl bg-white p-3 shadow-sm">
          <div className="flex items-center gap-2">
            <h2 className="text-base font-semibold">{s.code}</h2>
            {!counting && <StocktakeStatusBadge status={s.status} />}
            <span className="ml-auto text-slate-600">{t.progress(countedCount, lines.length)}</span>
          </div>
          {s.scope_note && <p className="break-words text-slate-600">{s.scope_note}</p>}
          {!counting && (
            <p role="status" className="mt-2 rounded bg-slate-100 px-2 py-1 text-slate-700">
              {s.status === 'balanced' ? f.readOnlyBalanced : f.readOnlyCancelled}
            </p>
          )}
          {counting && (
            <div className="mt-3">
              <span className={label}>{t.perScan}</span>
              <QtyStepper
                label={t.perScan}
                value={perScan}
                min={1000}
                invalid={perScan <= 0}
                disabled={locked}
                onChange={setPerScan}
              />
              <p className="mt-1 text-xs text-slate-500">{t.perScanHint}</p>
            </div>
          )}
        </section>

        {counting && (
          <ProductPicker
            mode="stocktake"
            size="lg"
            scanner={false}
            disabled={disabled}
            onPick={(hit) => void onPick(hit)}
          />
        )}

        {counting && flash && !camera && <FlashCard flash={flash} />}

        <div role="group" aria-label={f.filterLabel} className="flex gap-1 overflow-x-auto">
          {filters.map((k) => (
            <button
              key={k}
              type="button"
              aria-pressed={filter === k}
              onClick={() => setFilter(k)}
              className={`min-h-10 shrink-0 rounded-lg px-3 ${
                filter === k ? 'bg-blue-600 text-white' : 'bg-white text-slate-600'
              }`}
            >
              {f.filter[k]}
            </button>
          ))}
        </div>

        {lines.length === 0 ? (
          <p className="px-1 text-slate-500">{t.noLines}</p>
        ) : shown.length === 0 ? (
          <p className="px-1 text-slate-500">{f.noMatch}</p>
        ) : (
          <ul className="space-y-2">
            {shown.map((l) => (
              <li key={l.id}>
                <LineCard line={l} onOpen={counting ? () => setEditId(l.id) : undefined} />
              </li>
            ))}
          </ul>
        )}
      </div>

      {openPrompt && (
        <LotDialog
          product={openPrompt.product}
          initial={openPrompt.initial}
          onConfirm={confirmLot}
          onClose={() => setPrompt(null)}
        />
      )}
      {editLine && (
        <CountSheet
          key={editLine.id}
          line={editLine}
          onSave={(v) =>
            enqueue(() =>
              api.patch<Stocktake>(`${base}/lines/${editLine.id}`, { counted_qty_milli: v }),
            ).catch((e: unknown) => {
              reload();
              throw e;
            })
          }
          onRemove={() =>
            enqueue(() => api.del<Stocktake>(`${base}/lines/${editLine.id}`)).catch(
              (e: unknown) => {
                reload();
                throw e;
              },
            )
          }
          onClose={() => setEditId(null)}
        />
      )}
    </MobilePage>
  );
}

/**
 * Một phiếu kiểm kho trên điện thoại: quét liên tục cộng dồn số đếm (gửi lại an toàn với
 * `request_id`), hàng theo lô hỏi lô, chạm dòng để sửa số đếm. Không cân bằng / huỷ phiếu (A15).
 */
export function MobileStocktakePage() {
  const { id = '' } = useParams();
  return (
    <RequirePermission perm="stocktake.count">
      <StocktakeContent key={id} id={id} />
    </RequirePermission>
  );
}
