import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { useNavigate, useParams } from 'react-router';
import { MobilePage } from '@/app/MobileLayout';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { WriteLockNote } from '@/components/ConnectionBanner';
import { BottomSheet } from '@/components/mobile/BottomSheet';
import { FlashCard } from '@/components/mobile/FlashCard';
import { QtyStepper } from '@/components/mobile/QtyStepper';
import { ScanBar } from '@/components/mobile/ScanBar';
import type { ScanSource } from '@/components/mobile/ScanBar';
import { ProductPicker } from '@/components/ProductPicker';
import type { PickHit } from '@/components/ProductPicker';
import { inputCls, inputErrCls } from '@/components/styles';
import type { Product } from '@/features/catalog/productModel';
import { fetchBarcode } from '@/features/mobile/lookup/lookupModel';
import { StatusBadge } from '@/features/purchasing/PurchaseListPage';
import { baseQtyMilli, formatDay, missingExpiry } from '@/features/purchasing/purchaseModel';
import type { Purchase, PurchaseLine } from '@/features/purchasing/purchaseModel';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, errorMessage, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { formatQty, formatVnd } from '@/lib/format';
import { scanFeedback } from '@/lib/scanner/feedback';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { CompleteSheet } from './CompleteSheet';
import { ScanLineSheet } from './ScanLineSheet';
import type { ScanTarget } from './ScanLineSheet';

const t = vi.mobile.purchase;
const label = 'mb-1 block text-slate-600';

/** Sửa số lượng / HSD / số lô của một dòng (PATCH) hoặc xoá dòng. */
function LineEditSheet({
  orderId,
  line,
  onClose,
}: {
  orderId: string;
  line: PurchaseLine;
  onClose: () => void;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const locked = useWriteLock();
  const [qty, setQty] = useState(line.qty_milli);
  const [expiry, setExpiry] = useState(line.expiry_date ?? '');
  const [lotNo, setLotNo] = useState(line.lot_no ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const base = `/api/v1/purchases/${orderId}/lines/${line.id}`;

  let invalid: string | null = null;
  if (qty <= 0) invalid = vi.purchasing.form.errors.qtyPositive;
  else if (baseQtyMilli(qty, line.factor_milli) === null) {
    invalid = vi.purchasing.form.errors.qtyNotDivisible;
  } else if (line.track_lot && !expiry) invalid = t.needExpiry;

  async function run(send: () => Promise<Purchase>, done: string) {
    setBusy(true);
    setError(null);
    try {
      qc.setQueryData(['purchase', orderId], await send());
      toast.success(done);
      onClose();
    } catch (e) {
      setError(reasonMessage(e));
      void qc.invalidateQueries({ queryKey: ['purchase', orderId] });
    } finally {
      setBusy(false);
    }
  }

  const save = () =>
    void run(
      () =>
        api.patch<Purchase>(base, {
          qty_milli: qty,
          ...(line.track_lot ? { expiry_date: expiry || null, lot_no: lotNo.trim() || null } : {}),
        }),
      t.saved,
    );
  const remove = () => {
    setConfirmRemove(false);
    void run(() => api.del<Purchase>(base), t.removed);
  };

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
            onClick={save}
            disabled={invalid !== null || busy || locked}
            className="min-h-12 flex-1 rounded-lg bg-blue-600 text-base font-medium text-white disabled:opacity-50"
          >
            {t.save}
          </button>
        </div>
      }
    >
      <div className="space-y-4">
        <div>
          <p className="text-base font-semibold">{line.product_name}</p>
          <p className="font-mono text-xs text-slate-500">{line.sku}</p>
        </div>
        <div>
          <span className={label}>{t.qty}</span>
          <QtyStepper
            label={t.qty}
            value={qty}
            min={1000}
            unit={line.unit_name}
            onChange={setQty}
          />
        </div>
        {line.track_lot && (
          <div className="grid grid-cols-2 gap-3">
            <label className="block">
              <span className={label}>{t.expiry}</span>
              <input
                type="date"
                aria-label={t.expiry}
                value={expiry}
                onChange={(e) => setExpiry(e.target.value)}
                className={`${inputCls} min-h-11 rounded-lg ${expiry ? '' : inputErrCls}`}
              />
            </label>
            <label className="block">
              <span className={label}>{t.lotNo}</span>
              <input
                aria-label={t.lotNo}
                value={lotNo}
                maxLength={50}
                onChange={(e) => setLotNo(e.target.value)}
                className={`${inputCls} min-h-11 rounded-lg`}
              />
            </label>
          </div>
        )}
        {invalid && <p className="text-amber-700">{invalid}</p>}
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
        <WriteLockNote />
      </div>
      <ConfirmDialog
        open={confirmRemove}
        title={t.removeTitle(line.product_name)}
        confirmLabel={t.removeLine}
        danger
        onConfirm={remove}
        onCancel={() => setConfirmRemove(false)}
      />
    </BottomSheet>
  );
}

function LineCard({
  line,
  showCost,
  onOpen,
}: {
  line: PurchaseLine;
  showCost: boolean;
  onOpen?: () => void;
}) {
  const bad = missingExpiry(line);
  const body = (
    <>
      <span className="min-w-0 flex-1">
        <span className="block font-medium break-words">{line.product_name}</span>
        <span className="block text-slate-600">{formatQty(line.qty_milli, line.unit_name)}</span>
        {line.track_lot && (
          <span className={`block text-xs ${bad ? 'text-red-600' : 'text-slate-500'}`}>
            {line.expiry_date ? t.expiryOn(formatDay(line.expiry_date)) : t.needExpiry}
            {line.lot_no ? ` · ${line.lot_no}` : ''}
          </span>
        )}
      </span>
      {showCost && line.line_total != null && (
        <span className="shrink-0 font-medium">{formatVnd(line.line_total)}</span>
      )}
    </>
  );
  const cls = `flex w-full items-start gap-3 rounded-xl bg-white p-3 text-left shadow-sm ${
    bad ? 'ring-1 ring-red-300' : ''
  }`;
  return onOpen ? (
    <button type="button" onClick={onOpen} className={`${cls} active:bg-blue-50`}>
      {body}
    </button>
  ) : (
    <div className={cls}>{body}</div>
  );
}

type Sheet =
  | { kind: 'scan'; key: number; target: ScanTarget }
  | { kind: 'edit'; lineId: string }
  | { kind: 'complete' }
  | null;

function PurchaseContent({ id }: { id: string }) {
  const api = useApi();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const locked = useWriteLock();
  const canViewCost = useSession((s) => s.can('product.view_cost'));
  const canComplete = useSession((s) => s.can('purchase.complete'));
  const order = useQuery({
    queryKey: ['purchase', id],
    queryFn: () => api.get<Purchase>(`/api/v1/purchases/${id}`),
  });
  const [sheet, setSheet] = useState<Sheet>(null);
  const [camera, setCamera] = useState(false);
  const [seq, setSeq] = useState(0);
  /** Lỗi của mã vừa quét: hiện cả trong lớp phủ camera, nơi toast bị ẩn (A5). */
  const [scanError, setScanError] = useState<string | null>(null);

  const o = order.data;
  const isDraft = o?.status === 'draft';
  // Phiếu vừa được hoàn thành / huỷ ở máy khác (`purchase.changed`): đóng mọi thẻ đang mở.
  const openSheet = isDraft ? sheet : null;

  function openScan(target: ScanTarget) {
    setSeq((n) => n + 1);
    setSheet({ kind: 'scan', key: seq + 1, target });
  }

  async function onCode(code: string, source: ScanSource) {
    if (!isDraft || locked || openSheet) return 'continue' as const;
    try {
      const hit = await fetchBarcode(api, code, qc);
      // Nạp sẵn hàng để thẻ mở ra là đủ dữ liệu (lỗi thì thẻ tự báo).
      await qc.prefetchQuery({
        queryKey: ['product', hit.product_id],
        queryFn: () => api.get<Product>(`/api/v1/products/${hit.product_id}`),
      });
      setScanError(null);
      openScan({ productId: hit.product_id, unitId: hit.unit_id, fromCamera: source === 'camera' });
      return 'stop' as const;
    } catch (e) {
      scanFeedback('error');
      setScanError(
        e instanceof ApiError && e.code === 'NOT_FOUND' ? t.notFound(code) : errorMessage(e),
      );
      return 'continue' as const;
    }
  }

  function onPick(hit: PickHit) {
    if (!isDraft || locked) return;
    setScanError(null);
    openScan({ productId: hit.product_id, unitId: hit.unit_id, fromCamera: false });
  }

  if (order.isPending) {
    return (
      <MobilePage>
        <p className="text-slate-500">{vi.catalog.common.loading}</p>
      </MobilePage>
    );
  }
  if (!o) {
    return (
      <MobilePage>
        <p className="text-red-600">{errorMessage(order.error)}</p>
      </MobilePage>
    );
  }

  const editLine =
    openSheet?.kind === 'edit' ? o.lines.find((l) => l.id === openSheet.lineId) : undefined;
  const showComplete = isDraft && canComplete && canViewCost;
  const disabled = !isDraft || locked || openSheet !== null;

  return (
    <MobilePage
      bottom={
        isDraft ? (
          <ScanBar
            continuous
            disabled={disabled}
            hint={t.scanHint}
            camera={camera}
            onCameraChange={setCamera}
            onCode={onCode}
            overlay={
              scanError ? <FlashCard flash={{ kind: 'error', text: scanError }} /> : undefined
            }
          />
        ) : undefined
      }
    >
      <div className="space-y-3">
        <section className="rounded-xl bg-white p-3 shadow-sm">
          <div className="flex items-center gap-2">
            <h2 className="text-base font-semibold">{o.code}</h2>
            {!isDraft && <StatusBadge status={o.status} />}
            {canViewCost && o.total != null && (
              <span data-total className="ml-auto text-base font-semibold">
                {formatVnd(o.total)}
              </span>
            )}
          </div>
          <p className="text-slate-600">{o.supplier_name ?? t.noSupplier}</p>
          {!isDraft && (
            <p role="status" className="mt-2 rounded bg-slate-100 px-2 py-1 text-slate-700">
              {o.status === 'completed'
                ? vi.purchasing.form.readOnlyCompleted
                : vi.purchasing.form.readOnlyCancelled}
            </p>
          )}
          {showComplete && (
            <button
              type="button"
              onClick={() => setSheet({ kind: 'complete' })}
              disabled={locked || o.lines.length === 0}
              className="mt-3 min-h-11 w-full rounded-lg border border-blue-600 font-medium text-blue-700 disabled:opacity-50"
            >
              {t.complete}
            </button>
          )}
        </section>

        {isDraft && scanError && <FlashCard flash={{ kind: 'error', text: scanError }} />}

        {isDraft && (
          <ProductPicker
            mode="purchase"
            size="lg"
            scanner={false}
            disabled={disabled}
            onPick={onPick}
          />
        )}

        {o.lines.length === 0 ? (
          <p className="px-1 text-slate-500">{t.noLines}</p>
        ) : (
          <ul className="space-y-2">
            {o.lines.map((l) => (
              <li key={l.id}>
                <LineCard
                  line={l}
                  showCost={canViewCost}
                  onOpen={isDraft ? () => setSheet({ kind: 'edit', lineId: l.id }) : undefined}
                />
              </li>
            ))}
          </ul>
        )}
      </div>

      {openSheet?.kind === 'scan' && (
        <ScanLineSheet
          key={openSheet.key}
          orderId={id}
          target={openSheet.target}
          onClose={() => setSheet(null)}
          onAdded={(scanAgain) => {
            setSheet(null);
            if (scanAgain) setCamera(true);
          }}
        />
      )}
      {editLine && <LineEditSheet orderId={id} line={editLine} onClose={() => setSheet(null)} />}
      {openSheet?.kind === 'complete' && (
        <CompleteSheet
          order={o}
          onClose={() => setSheet(null)}
          onDone={() => {
            setSheet(null);
            void navigate('/purchases');
          }}
        />
      )}
    </MobilePage>
  );
}

/** Một phiếu nhập trên điện thoại: quét / tìm hàng → thẻ hàng → thêm vào phiếu; hoàn thành khi có quyền. */
export function MobilePurchasePage() {
  const { id = '' } = useParams();
  return (
    <RequirePermission perm="purchase.create">
      <PurchaseContent key={id} id={id} />
    </RequirePermission>
  );
}
