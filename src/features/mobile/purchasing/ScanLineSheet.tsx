import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ImageOff } from 'lucide-react';
import { useState } from 'react';
import { WriteLockNote } from '@/components/ConnectionBanner';
import { BottomSheet } from '@/components/mobile/BottomSheet';
import { QtyStepper } from '@/components/mobile/QtyStepper';
import { MoneyInput } from '@/components/NumberInputs';
import { inputCls, inputErrCls } from '@/components/styles';
import type { Product } from '@/features/catalog/productModel';
import type { Purchase } from '@/features/purchasing/purchaseModel';
import { lineTotal } from '@/features/purchasing/purchaseModel';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, errorMessage, reasonMessage } from '@/lib/api/errors';
import { imageUrl, useApi, useBaseUrl } from '@/lib/api/hooks';
import { sendWithRetry, WRITE_UNCERTAIN } from '@/lib/api/retryWrite';
import { formatQty, formatVnd } from '@/lib/format';
import { canScanCamera } from '@/lib/native';
import { scanFeedback } from '@/lib/scanner/feedback';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import {
  defaultPurchaseUnit,
  lineDraftValid,
  priceMode,
  purchaseUnits,
} from './mobilePurchaseModel';
import type { LineDraft } from './mobilePurchaseModel';

const t = vi.mobile.purchase;

/** Hàng vừa quét / chọn, cần mở thẻ. */
export interface ScanTarget {
  productId: string;
  /** Đơn vị của mã vừa quét (chọn theo tên thì không có). */
  unitId?: string;
  /** Mở từ camera: mặc định bật "Quét tiếp". */
  fromCamera: boolean;
}

export interface ScanLineSheetProps {
  orderId: string;
  target: ScanTarget;
  onClose: () => void;
  /** Đã thêm vào phiếu; `scanAgain`: người dùng muốn mở lại camera. */
  onAdded: (scanAgain: boolean) => void;
}

const label = 'mb-1 block text-slate-600';

function SheetForm({
  orderId,
  target,
  product,
  onClose,
  onAdded,
}: ScanLineSheetProps & { product: Product }) {
  const api = useApi();
  const qc = useQueryClient();
  const baseUrl = useBaseUrl();
  const locked = useWriteLock();
  const mode = useSession((s) => priceMode(s.permissions));
  const units = purchaseUnits(product);
  const [draft, setDraft] = useState<LineDraft>(() => ({
    unitId: defaultPurchaseUnit(product, target.unitId)?.id ?? '',
    qtyMilli: 1000,
    price: null,
    lotNo: '',
    expiry: '',
  }));
  const [scanAgain, setScanAgain] = useState(target.fromCamera);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const unit = product.units.find((u) => u.id === draft.unitId);
  const lastPrice = unit?.last_purchase_price ?? null;
  const invalid = lineDraftValid(draft, product);
  const set = (patch: Partial<LineDraft>) => {
    setError(null);
    setDraft((d) => ({ ...d, ...patch }));
  };

  async function add() {
    if (invalid || locked || sending || !unit) return;
    setSending(true);
    setError(null);
    const body = {
      product_id: product.id,
      unit_id: unit.id,
      qty_milli: draft.qtyMilli,
      // Chỉ gửi giá khi người dùng sửa; không thì máy chính lấy giá nhập gần nhất.
      ...(draft.price !== null && mode === 'edit' ? { unit_price: draft.price } : {}),
      ...(product.track_lot
        ? { expiry_date: draft.expiry, lot_no: draft.lotNo.trim() || null }
        : {}),
      merge: true,
    };
    try {
      const order = await sendWithRetry((rid) =>
        api.post<Purchase>(`/api/v1/purchases/${orderId}/lines`, { ...body, request_id: rid }),
      );
      qc.setQueryData(['purchase', orderId], order);
      scanFeedback('ok');
      toast.success(t.added(formatQty(draft.qtyMilli, unit.name), product.name));
      onAdded(scanAgain && canScanCamera());
    } catch (e) {
      scanFeedback('error');
      if (e instanceof ApiError && e.code === WRITE_UNCERTAIN) {
        // Không tự gửi thêm: tải lại phiếu để người dùng xem dòng đã có chưa (RF2).
        toast.error(t.uncertain);
        void qc.invalidateQueries({ queryKey: ['purchase', orderId] });
        onClose();
        return;
      }
      setError(reasonMessage(e));
    } finally {
      setSending(false);
    }
  }

  const price = draft.price ?? lastPrice ?? 0;
  return (
    <BottomSheet
      open
      onClose={onClose}
      title={t.sheetTitle}
      footer={
        <button
          type="button"
          onClick={() => void add()}
          disabled={invalid !== null || locked || sending}
          className="min-h-12 w-full rounded-lg bg-blue-600 text-base font-medium text-white disabled:opacity-50"
        >
          {sending ? t.adding : t.add}
        </button>
      }
    >
      <div className="space-y-4">
        <div className="flex gap-3">
          {product.primary_image_id ? (
            <img
              src={imageUrl(baseUrl, product.primary_image_id, 'thumb')}
              alt={vi.mobile.lookup.image(product.name)}
              className="h-16 w-16 shrink-0 rounded-lg bg-slate-100 object-cover"
            />
          ) : (
            <div className="flex h-16 w-16 shrink-0 items-center justify-center rounded-lg bg-slate-100 text-slate-400">
              <ImageOff size={20} aria-hidden />
            </div>
          )}
          <div className="min-w-0">
            <p className="text-base font-semibold break-words">{product.name}</p>
            <p className="font-mono text-xs text-slate-500">{product.sku}</p>
            {!product.active && (
              <span className="mt-1 inline-block rounded bg-slate-200 px-2 py-0.5 text-xs font-medium text-slate-700">
                {vi.mobile.lookup.inactive}
              </span>
            )}
          </div>
        </div>

        <fieldset>
          <legend className={label}>{t.unit}</legend>
          <div className="flex flex-wrap gap-2">
            {units.map((u) => (
              <button
                key={u.id}
                type="button"
                aria-pressed={u.id === draft.unitId}
                onClick={() => set({ unitId: u.id, price: null })}
                className={`min-h-11 rounded-lg border px-4 text-base ${
                  u.id === draft.unitId
                    ? 'border-blue-600 bg-blue-50 font-semibold text-blue-700'
                    : 'border-slate-300 bg-white'
                }`}
              >
                {u.name}
              </button>
            ))}
          </div>
        </fieldset>

        <div>
          <span className={label}>{t.qty}</span>
          <QtyStepper
            label={t.qty}
            value={draft.qtyMilli}
            min={1000}
            unit={unit?.name}
            onChange={(n) => set({ qtyMilli: n })}
          />
        </div>

        {mode === 'edit' && (
          <label className="block">
            <span className={label}>{t.price}</span>
            <MoneyInput
              aria-label={t.price}
              value={price}
              onChange={(n) => set({ price: n })}
              className="min-h-11 rounded-lg text-base"
            />
          </label>
        )}
        {mode === 'readonly' && (
          <p className="flex justify-between">
            <span className="text-slate-600">{t.lastPrice}</span>
            <span data-price className="font-medium">
              {lastPrice === null ? t.noPrice : formatVnd(lastPrice)}
            </span>
          </p>
        )}
        {mode !== 'hidden' && (
          <p className="flex justify-between">
            <span className="text-slate-600">{t.lineTotal}</span>
            <span className="font-semibold">{formatVnd(lineTotal(draft.qtyMilli, price, 0))}</span>
          </p>
        )}

        {product.track_lot && (
          <div className="grid grid-cols-2 gap-3">
            <label className="block">
              <span className={label}>{t.expiry}</span>
              <input
                type="date"
                aria-label={t.expiry}
                aria-invalid={!draft.expiry}
                required
                value={draft.expiry}
                onChange={(e) => set({ expiry: e.target.value })}
                className={`${inputCls} min-h-11 rounded-lg ${draft.expiry ? '' : inputErrCls}`}
              />
            </label>
            <label className="block">
              <span className={label}>{t.lotNo}</span>
              <input
                aria-label={t.lotNo}
                value={draft.lotNo}
                maxLength={50}
                onChange={(e) => set({ lotNo: e.target.value })}
                className={`${inputCls} min-h-11 rounded-lg`}
              />
            </label>
          </div>
        )}

        {canScanCamera() && (
          <label className="flex min-h-11 items-center gap-3">
            <input
              type="checkbox"
              checked={scanAgain}
              onChange={(e) => setScanAgain(e.target.checked)}
              className="h-5 w-5"
            />
            <span>{t.continueScan}</span>
          </label>
        )}

        {invalid && <p className="text-amber-700">{invalid}</p>}
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
        <WriteLockNote />
      </div>
    </BottomSheet>
  );
}

/**
 * Thẻ hàng sau mỗi lần quét / chọn (spec 9.3): đơn vị, số lượng, giá nhập theo quyền (RF3), lô /
 * hạn dùng (bắt buộc với hàng theo lô, A14). "Thêm vào phiếu" gộp vào dòng sẵn có (`merge`) và gửi
 * lại an toàn khi Wi-Fi chập chờn (cùng `request_id`, RF2).
 */
export function ScanLineSheet(props: ScanLineSheetProps) {
  const api = useApi();
  const id = props.target.productId;
  const product = useQuery({
    queryKey: ['product', id],
    queryFn: () => api.get<Product>(`/api/v1/products/${id}`),
  });
  if (product.data) return <SheetForm {...props} product={product.data} />;
  return (
    <BottomSheet open onClose={props.onClose} title={t.sheetTitle}>
      <p className={product.isError ? 'text-red-600' : 'text-slate-500'}>
        {product.isError ? errorMessage(product.error) : vi.catalog.common.loading}
      </p>
    </BottomSheet>
  );
}
