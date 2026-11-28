import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ImageOff } from 'lucide-react';
import { useState } from 'react';
import { MobilePage } from '@/app/MobileLayout';
import { RequirePermission } from '@/app/RequirePermission';
import { BottomSheet } from '@/components/mobile/BottomSheet';
import { FlashCard } from '@/components/mobile/FlashCard';
import { ScanBar } from '@/components/mobile/ScanBar';
import { ProductPicker } from '@/components/ProductPicker';
import type { PickHit } from '@/components/ProductPicker';
import type { Product } from '@/features/catalog/productModel';
import { formatDay } from '@/features/purchasing/purchaseModel';
import type { LotStock } from '@/features/stock/stockModel';
import { errorMessage } from '@/lib/api/errors';
import { imageUrl, useApi, useBaseUrl } from '@/lib/api/hooks';
import { formatStockQty, formatVnd } from '@/lib/format';
import { scanFeedback } from '@/lib/scanner/feedback';
import { vi } from '@/locales/vi';
import { displayUnits, lookupCode, saleUnits, stockSummary } from './lookupModel';

const t = vi.mobile.lookup;

interface Current {
  productId: string;
  /** Đơn vị của mã vừa quét (tô đậm giá); chọn theo tên thì không có. */
  unitId?: string;
}

const statusCls: Record<LotStock['status'], string> = {
  ok: 'bg-emerald-50 text-emerald-700',
  expiring: 'bg-amber-100 text-amber-800',
  expired: 'bg-red-100 text-red-700',
};

/** Thẻ hàng: ảnh, tên, giá bán từng đơn vị (đơn vị vừa quét tô đậm), tổng tồn, bảng lô. */
function ProductCard({
  product,
  lots,
  unitId,
  onImage,
}: {
  product: Product;
  lots: LotStock[] | undefined;
  unitId?: string;
  onImage: () => void;
}) {
  const baseUrl = useBaseUrl();
  const units = saleUnits(product);
  const byLot = (lots ?? []).filter((l) => l.lot_id);
  return (
    <section aria-label={product.name} className="space-y-3 rounded-xl bg-white p-4 shadow-sm">
      <div className="flex gap-3">
        {product.primary_image_id ? (
          <button
            type="button"
            aria-label={t.viewImage}
            onClick={onImage}
            className="h-20 w-20 shrink-0 overflow-hidden rounded-lg bg-slate-100"
          >
            <img
              src={imageUrl(baseUrl, product.primary_image_id, 'thumb')}
              alt={t.image(product.name)}
              className="h-full w-full object-cover"
            />
          </button>
        ) : (
          <div className="flex h-20 w-20 shrink-0 items-center justify-center rounded-lg bg-slate-100 text-slate-400">
            <ImageOff size={24} aria-hidden />
          </div>
        )}
        <div className="min-w-0 flex-1">
          <h2 className="text-lg leading-snug font-semibold break-words">{product.name}</h2>
          <p className="font-mono text-xs text-slate-500">{product.sku}</p>
          {!product.active && (
            <span className="mt-1 inline-block rounded bg-slate-200 px-2 py-0.5 text-xs font-medium text-slate-700">
              {t.inactive}
            </span>
          )}
        </div>
      </div>

      <div>
        <h3 className="mb-1 text-xs font-medium text-slate-500 uppercase">{t.prices}</h3>
        <ul className="divide-y divide-slate-100">
          {units.map((u) => {
            const scanned = u.id === unitId;
            return (
              <li
                key={u.id}
                data-scanned={scanned ? 'true' : undefined}
                aria-current={scanned ? 'true' : undefined}
                title={scanned ? t.scanned : undefined}
                className={`flex items-center justify-between px-2 py-2 text-base ${
                  scanned ? 'rounded-lg bg-blue-50 font-bold text-blue-800' : ''
                }`}
              >
                <span>{u.name}</span>
                <span>{formatVnd(u.sale_price)}</span>
              </li>
            );
          })}
        </ul>
      </div>

      <div>
        <h3 className="mb-1 text-xs font-medium text-slate-500 uppercase">{t.stock}</h3>
        {lots === undefined ? (
          <p className="text-slate-500">{vi.catalog.common.loading}</p>
        ) : (
          <p data-stock className="text-base font-semibold">
            {lots.length === 0 ? t.noStock : stockSummary(lots, product)}
          </p>
        )}
      </div>

      {byLot.length > 0 && (
        <div>
          <h3 className="mb-1 text-xs font-medium text-slate-500 uppercase">{t.lots}</h3>
          <ul className="divide-y divide-slate-100">
            {(lots ?? []).map((l) => (
              <li
                key={l.lot_id ?? 'none'}
                data-status={l.status}
                className="flex flex-wrap items-center gap-x-3 gap-y-1 py-2"
              >
                <span className="min-w-0 flex-1">
                  <span className="block font-medium">
                    {l.lot_id ? l.lot_no || vi.stock.lots.noLotNo : vi.stock.lots.notByLot}
                  </span>
                  {l.expiry_date && (
                    <span className="block text-xs text-slate-500">
                      {vi.stock.lots.expiry} {formatDay(l.expiry_date)}
                    </span>
                  )}
                </span>
                <span className="shrink-0 text-right">
                  {formatStockQty(l.qty_milli, displayUnits(product))}
                </span>
                {l.days_left != null && l.status !== 'ok' && (
                  <span
                    className={`w-full rounded px-2 py-0.5 text-xs font-medium ${statusCls[l.status]}`}
                  >
                    {vi.lotStatus[l.status]} · {vi.daysLeft(l.days_left)}
                  </span>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}

/** Thẻ gọn hiện trong lớp phủ camera khi quét liên tục. */
function OverlayCard({
  product,
  lots,
  unitId,
}: {
  product: Product;
  lots?: LotStock[];
  unitId?: string;
}) {
  const unit = product.units.find((u) => u.id === unitId) ?? saleUnits(product)[0];
  return (
    <div className="space-y-0.5">
      <p className="truncate text-base font-semibold">{product.name}</p>
      <p className="flex justify-between">
        <span>{unit && `${unit.name} · ${formatVnd(unit.sale_price)}`}</span>
        {lots && <span className="font-medium">{stockSummary(lots, product)}</span>}
      </p>
    </div>
  );
}

function LookupContent() {
  const api = useApi();
  const qc = useQueryClient();
  const baseUrl = useBaseUrl();
  const [current, setCurrent] = useState<Current | null>(null);
  /**
   * Lỗi của lần tra vừa rồi (mã lạ, mã cân, lỗi mạng). Hiện ngay trên trang **và** trong lớp phủ
   * camera (toast bị ẩn khi đang quét); thẻ hàng trước bị bỏ để không đọc nhầm giá của hàng cũ.
   */
  const [error, setError] = useState<string | null>(null);
  const [imageOpen, setImageOpen] = useState(false);
  const productId = current?.productId ?? '';
  // Cùng key với `lookupCode` (đã nạp sẵn) và với desktop, nên tự làm mới theo
  // `product.changed` / `stock.changed`.
  const product = useQuery({
    queryKey: ['product', productId],
    queryFn: () => api.get<Product>(`/api/v1/products/${productId}`),
    enabled: current !== null,
  });
  const lots = useQuery({
    queryKey: ['stock-lots', productId],
    queryFn: () => api.get<LotStock[]>(`/api/v1/stock/${productId}/lots`),
    enabled: current !== null,
  });

  function fail(text: string) {
    scanFeedback('error');
    setCurrent(null);
    setError(text);
  }

  async function onCode(code: string) {
    try {
      const r = await lookupCode(api, code, qc);
      if (r.kind === 'found') {
        setError(null);
        setCurrent({ productId: r.product.id, unitId: r.unitId });
        return;
      }
      fail(r.kind === 'scale-code' ? t.scaleCode : t.notFound(code));
    } catch (e) {
      fail(errorMessage(e));
    }
  }

  function onPick(hit: PickHit) {
    setError(null);
    setCurrent({ productId: hit.product_id, unitId: hit.unit_id });
  }

  const p = product.data;
  return (
    <MobilePage
      bottom={
        <ScanBar
          continuous
          submitLabel={t.submit}
          onCode={async (code) => {
            await onCode(code);
            return 'continue' as const;
          }}
          overlay={
            error ? (
              <FlashCard flash={{ kind: 'error', text: error }} />
            ) : p ? (
              <OverlayCard product={p} lots={lots.data} unitId={current?.unitId} />
            ) : undefined
          }
        />
      }
    >
      <div className="space-y-3">
        <ProductPicker mode="lookup" size="lg" scanner={false} onPick={onPick} />
        {error && <FlashCard flash={{ kind: 'error', text: error }} />}
        {current === null && !error && <p className="px-1 text-slate-500">{t.empty}</p>}
        {current !== null && !p && (
          <p className="px-1 text-slate-500">
            {product.isError ? errorMessage(product.error) : t.loading}
          </p>
        )}
        {p && (
          <ProductCard
            product={p}
            lots={lots.data}
            unitId={current?.unitId}
            onImage={() => setImageOpen(true)}
          />
        )}
      </div>
      {p?.primary_image_id && (
        <BottomSheet open={imageOpen} onClose={() => setImageOpen(false)} title={p.name}>
          <img
            src={imageUrl(baseUrl, p.primary_image_id, 'full')}
            alt={t.image(p.name)}
            className="mx-auto max-h-[70dvh] w-full object-contain"
          />
        </BottomSheet>
      )}
    </MobilePage>
  );
}

/** Tra cứu (spec 9.3): quét / tìm → tên, ảnh, giá bán các đơn vị, tồn theo lô. */
export function LookupPage() {
  return (
    <RequirePermission perm="product.view">
      <LookupContent />
    </RequirePermission>
  );
}
