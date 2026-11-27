import { useQueries, useQuery, useQueryClient } from '@tanstack/react-query';
import { ArrowLeft, Plus, Trash2 } from 'lucide-react';
import { useRef, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { MilliInput, MoneyInput } from '@/components/NumberInputs';
import { ProductPicker } from '@/components/ProductPicker';
import type { PickHit } from '@/components/ProductPicker';
import { btnPrimary, inputCls, inputErrCls } from '@/components/styles';
import type { Product, SupplierPage } from '@/features/catalog/productModel';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateInventory } from '@/lib/api/invalidate';
import { formatQty, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { baseQtyMilli, formatDay, lineTotal } from './purchaseModel';
import type {
  CreatePurchaseReturn,
  LotStock,
  Purchase,
  PurchaseLine,
  PurchasePage,
  PurchaseReturn,
  RefundMethod,
} from './purchaseModel';

const t = vi.purchasing.returns;
const REFUNDS: RefundMethod[] = ['debt', 'cash', 'transfer'];

interface DraftLine {
  key: number;
  product: Product;
  unitId: string;
  lotId: string;
  qty: number;
  price: number;
}

function lineError(l: DraftLine): string | undefined {
  const unit = l.product.units.find((u) => u.id === l.unitId);
  if (l.qty <= 0) return t.errors.qtyPositive;
  if (unit && baseQtyMilli(l.qty, unit.factor_milli) === null) return t.errors.qtyNotDivisible;
  if (l.product.track_lot && !l.lotId) return t.errors.lot;
  return undefined;
}

function PurchaseReturnContent() {
  const api = useApi();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const canOpenOrder = useSession((s) => s.can('purchase.create'));
  // Thiếu quyền xem giá vốn: không thấy giá nhập nên không tự đặt giá trả; máy chính lấy giá
  // theo phiếu nhập gốc hoặc giá nhập gần nhất.
  const canViewCost = useSession((s) => s.can('product.view_cost'));
  const [params] = useSearchParams();
  const [supplierId, setSupplierId] = useState(params.get('supplier') ?? '');
  const [orderId, setOrderId] = useState(params.get('order') ?? '');
  const [lines, setLines] = useState<DraftLine[]>([]);
  const [refund, setRefund] = useState<RefundMethod>('debt');
  const [note, setNote] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [showErrors, setShowErrors] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const nextKey = useRef(1);

  const suppliers = useQuery({
    queryKey: ['suppliers', { picker: true }],
    queryFn: () => api.get<SupplierPage>('/api/v1/suppliers', { limit: 200 }),
    retry: false,
  });
  // Đọc phiếu nhập cần quyền xem phiếu nhập; thiếu quyền thì vẫn trả theo mã phiếu được.
  const order = useQuery({
    queryKey: ['purchase', orderId],
    queryFn: () => api.get<Purchase>(`/api/v1/purchases/${orderId}`),
    enabled: orderId !== '',
    retry: false,
  });
  const effectiveSupplier = supplierId || order.data?.supplier_id || '';
  const orders = useQuery({
    queryKey: ['purchases', { status: 'completed', supplier_id: effectiveSupplier, limit: 100 }],
    queryFn: () =>
      api.get<PurchasePage>('/api/v1/purchases', {
        status: 'completed',
        supplier_id: effectiveSupplier,
        limit: 100,
      }),
    enabled: effectiveSupplier !== '',
    retry: false,
  });

  const lotProducts = [
    ...new Set(lines.filter((l) => l.product.track_lot).map((l) => l.product.id)),
  ];
  const lotQueries = useQueries({
    queries: lotProducts.map((pid) => ({
      queryKey: ['stock-lots', pid],
      queryFn: () => api.get<LotStock[]>(`/api/v1/stock/${pid}/lots`),
    })),
  });
  const lotsOf = new Map<string, LotStock[]>();
  lotProducts.forEach((pid, i) => {
    const d = lotQueries[i]?.data;
    if (d)
      lotsOf.set(
        pid,
        d.filter((l) => l.lot_id),
      );
  });

  const orderLines = order.data?.status === 'completed' ? order.data.lines : [];

  /** Giá trả mặc định: giá trên phiếu nhập gốc (cùng hàng, đơn vị), không thì giá nhập gần nhất. */
  function defaultPrice(product: Product, unitId: string): number {
    const fromOrder = orderLines.find((l) => l.product_id === product.id && l.unit_id === unitId);
    if (fromOrder?.unit_price != null) return fromOrder.unit_price;
    return product.units.find((u) => u.id === unitId)?.last_purchase_price ?? 0;
  }

  async function addProduct(hit: PickHit, from?: PurchaseLine) {
    setError(null);
    try {
      const product = await qc.fetchQuery({
        queryKey: ['product', hit.product_id],
        queryFn: () => api.get<Product>(`/api/v1/products/${hit.product_id}`),
      });
      const unit =
        product.units.find((u) => u.id === hit.unit_id) ??
        product.units.find((u) => u.is_default_purchase) ??
        product.units[0];
      if (!unit) return;
      let lotId = '';
      if (product.track_lot) {
        const lots = (
          await qc.fetchQuery({
            queryKey: ['stock-lots', product.id],
            queryFn: () => api.get<LotStock[]>(`/api/v1/stock/${product.id}/lots`),
          })
        ).filter((l) => l.lot_id);
        const match = from
          ? lots.find(
              (l) =>
                (l.expiry_date ?? '') === (from.expiry_date ?? '') &&
                (l.lot_no ?? '') === (from.lot_no ?? ''),
            )
          : undefined;
        lotId = match?.lot_id ?? (lots.length === 1 ? (lots[0]!.lot_id ?? '') : '');
      }
      setLines((ls) => {
        const same = ls.find(
          (l) => l.product.id === product.id && l.unitId === unit.id && l.lotId === lotId,
        );
        if (same && !product.track_lot)
          return ls.map((l) => (l === same ? { ...l, qty: l.qty + 1000 } : l));
        return [
          ...ls,
          {
            key: nextKey.current++,
            product,
            unitId: unit.id,
            lotId,
            qty: 1000,
            price: from?.unit_price ?? defaultPrice(product, unit.id),
          },
        ];
      });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  function update(key: number, change: Partial<DraftLine>) {
    setLines((ls) => ls.map((l) => (l.key === key ? { ...l, ...change } : l)));
  }

  const total = lines.reduce((s, l) => s + lineTotal(l.qty, l.price, 0), 0);

  function requestSubmit() {
    setShowErrors(true);
    const err = !effectiveSupplier
      ? t.errors.supplier
      : lines.length === 0
        ? t.errors.noLines
        : (lines.map(lineError).find((e) => e !== undefined) ?? null);
    setError(err);
    if (!err) setConfirm(true);
  }

  async function submit() {
    setConfirm(false);
    setSubmitting(true);
    const body: CreatePurchaseReturn = {
      supplier_id: effectiveSupplier,
      purchase_order_id: orderId || null,
      refund_method: refund,
      note: note.trim(),
      lines: lines.map((l) => ({
        product_id: l.product.id,
        unit_id: l.unitId,
        lot_id: l.product.track_lot ? l.lotId : null,
        qty_milli: l.qty,
        ...(canViewCost ? { unit_price: l.price } : {}),
      })),
    };
    try {
      const r = await api.post<PurchaseReturn>('/api/v1/purchase-returns', body);
      toast.success(t.created(r.code));
      invalidateInventory(qc);
      qc.setQueryData(['purchase-return', r.id], r);
      void navigate(`/purchase-returns/${r.id}`);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSubmitting(false);
    }
  }

  const supplierItems = suppliers.data?.items ?? [];
  const supplierOptions =
    effectiveSupplier && !supplierItems.some((s) => s.id === effectiveSupplier)
      ? [
          {
            id: effectiveSupplier,
            name: order.data?.supplier_name ?? effectiveSupplier,
          },
          ...supplierItems,
        ]
      : supplierItems;
  const orderItems = orders.data?.items ?? [];
  const orderOptions =
    orderId && !orderItems.some((o) => o.id === orderId)
      ? [{ id: orderId, code: order.data?.code ?? orderId }, ...orderItems]
      : orderItems;
  const th = 'px-2 py-2 text-left font-medium text-slate-600';

  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        {orderId && canOpenOrder ? (
          <Link
            to={`/purchases/${orderId}`}
            aria-label={t.backToOrder(order.data?.code ?? '')}
            title={t.backToOrder(order.data?.code ?? '')}
            className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
          >
            <ArrowLeft size={16} />
          </Link>
        ) : (
          <Link
            to="/purchase-returns"
            aria-label={vi.purchasing.returnDetail.back}
            title={vi.purchasing.returnDetail.back}
            className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
          >
            <ArrowLeft size={16} />
          </Link>
        )}
        <h1 className="text-lg font-semibold">{t.title}</h1>
      </div>

      <div className="flex flex-wrap items-end gap-3">
        <label className="block w-72">
          <span className="mb-1 block text-slate-600">{t.supplier}</span>
          <select
            value={effectiveSupplier}
            onChange={(e) => {
              setSupplierId(e.target.value);
              // Phiếu nhập gốc phải cùng NCC.
              if (e.target.value !== order.data?.supplier_id) setOrderId('');
            }}
            className={`${inputCls} ${showErrors && !effectiveSupplier ? inputErrCls : ''}`}
          >
            <option value="">{t.pickSupplier}</option>
            {supplierOptions.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
        </label>
        <label className="block w-56">
          <span className="mb-1 block text-slate-600">{t.order}</span>
          <select
            value={orderId}
            disabled={!effectiveSupplier}
            onChange={(e) => setOrderId(e.target.value)}
            className={inputCls}
          >
            <option value="">{t.noOrder}</option>
            {orderOptions.map((o) => (
              <option key={o.id} value={o.id}>
                {o.code}
              </option>
            ))}
          </select>
        </label>
        <ProductPicker
          mode="purchase"
          onPick={(hit) => void addProduct(hit)}
          disabled={confirm}
          className="w-[28rem]"
        />
      </div>

      {orderLines.length > 0 && (
        <div className="flex flex-wrap gap-2">
          {orderLines.map((l) => (
            <button
              key={l.id}
              type="button"
              onClick={() => void addProduct({ product_id: l.product_id, unit_id: l.unit_id }, l)}
              className="inline-flex items-center gap-1 rounded-full border border-slate-300 bg-white px-3 py-1 hover:bg-blue-50"
            >
              <Plus size={12} />
              {`${l.product_name} · ${formatQty(l.qty_milli, l.unit_name)}`}
              {l.expiry_date && ` · ${formatDay(l.expiry_date)}`}
            </button>
          ))}
        </div>
      )}

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 z-10 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-10`}>#</th>
              <th className={th}>{t.product}</th>
              <th className={`${th} w-32`}>{t.unit}</th>
              <th className={`${th} w-72`}>{t.lot}</th>
              <th className={`${th} w-28 text-right`}>{t.qty}</th>
              {canViewCost && <th className={`${th} w-36 text-right`}>{t.unitPrice}</th>}
              {canViewCost && <th className={`${th} w-36 text-right`}>{t.lineTotal}</th>}
              <th className="w-10" />
            </tr>
          </thead>
          <tbody>
            {lines.map((l, i) => {
              const unit = l.product.units.find((u) => u.id === l.unitId);
              const err = showErrors ? lineError(l) : undefined;
              const lots = lotsOf.get(l.product.id) ?? [];
              const qtyBad =
                showErrors &&
                (l.qty <= 0 ||
                  (unit !== undefined && baseQtyMilli(l.qty, unit.factor_milli) === null));
              return (
                <tr
                  key={l.key}
                  data-invalid={err ? 'true' : undefined}
                  title={err}
                  className={`border-b border-slate-100 ${err ? 'bg-red-50' : ''}`}
                >
                  <td className="px-2 py-1.5 text-slate-500">{i + 1}</td>
                  <td className="px-2 py-1.5">
                    <div>{l.product.name}</div>
                    <div className="font-mono text-xs text-slate-500">{l.product.sku}</div>
                  </td>
                  <td className="px-2 py-1.5">
                    <select
                      aria-label={t.unit}
                      value={l.unitId}
                      onChange={(e) =>
                        update(l.key, {
                          unitId: e.target.value,
                          price: defaultPrice(l.product, e.target.value),
                        })
                      }
                      className={inputCls}
                    >
                      {l.product.units.map((u) => (
                        <option key={u.id} value={u.id}>
                          {u.name}
                        </option>
                      ))}
                    </select>
                  </td>
                  <td className="px-2 py-1.5">
                    {l.product.track_lot && (
                      <select
                        aria-label={t.lot}
                        aria-invalid={showErrors && !l.lotId}
                        value={l.lotId}
                        onChange={(e) => update(l.key, { lotId: e.target.value })}
                        className={`${inputCls} ${showErrors && !l.lotId ? inputErrCls : ''}`}
                      >
                        <option value="">{lots.length > 0 ? t.pickLot : t.noLots}</option>
                        {lots.map((lot) => (
                          <option key={lot.lot_id} value={lot.lot_id ?? ''}>
                            {t.lotOption(
                              lot.lot_no || t.noLotNo,
                              lot.expiry_date ? formatDay(lot.expiry_date) : '—',
                              formatQty(lot.qty_milli, l.product.base_unit),
                            )}
                          </option>
                        ))}
                      </select>
                    )}
                  </td>
                  <td className="px-2 py-1.5">
                    <MilliInput
                      aria-label={t.qty}
                      value={l.qty}
                      invalid={qtyBad}
                      onChange={(n) => update(l.key, { qty: n })}
                    />
                  </td>
                  {canViewCost && (
                    <td className="px-2 py-1.5">
                      <MoneyInput
                        aria-label={t.unitPrice}
                        value={l.price}
                        onChange={(n) => update(l.key, { price: n })}
                      />
                    </td>
                  )}
                  {canViewCost && (
                    <td className="px-2 py-1.5 text-right font-medium">
                      {formatVnd(lineTotal(l.qty, l.price, 0))}
                    </td>
                  )}
                  <td className="px-1 py-1.5 text-right">
                    <button
                      type="button"
                      aria-label={t.removeLine}
                      title={t.removeLine}
                      onClick={() => setLines((ls) => ls.filter((x) => x.key !== l.key))}
                      className="rounded p-1.5 text-red-600 hover:bg-red-50"
                    >
                      <Trash2 size={14} />
                    </button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
        {lines.length === 0 && <p className="p-4 text-slate-500">{t.noLines}</p>}
      </div>

      <div className="flex flex-wrap items-end gap-4 rounded-lg bg-white p-3 shadow-sm">
        <label className="block min-w-64 flex-1">
          <span className="mb-1 block text-slate-600">{t.note}</span>
          <input value={note} onChange={(e) => setNote(e.target.value)} className={inputCls} />
        </label>
        <fieldset className="flex items-center gap-3">
          <legend className="mb-1 text-slate-600">{t.refundMethod}</legend>
          {REFUNDS.map((m) => (
            <label key={m} className="flex items-center gap-1.5 py-1.5">
              <input
                type="radio"
                name="refund"
                value={m}
                checked={refund === m}
                onChange={() => setRefund(m)}
              />
              {vi.purchasing.refundMethod[m]}
            </label>
          ))}
        </fieldset>
        {canViewCost && (
          <div className="w-40">
            <span className="mb-1 block text-slate-600">{t.total}</span>
            <span className="block py-1.5 text-right text-base font-semibold">
              {formatVnd(total)}
            </span>
          </div>
        )}
        <button
          type="button"
          onClick={requestSubmit}
          disabled={submitting}
          className={`${btnPrimary} py-2`}
        >
          {t.submit}
        </button>
        {error && (
          <p role="alert" className="w-full text-red-600">
            {error}
          </p>
        )}
      </div>

      <ConfirmDialog
        open={confirm}
        title={t.confirm}
        body={
          canViewCost
            ? t.confirmBody(formatVnd(total), vi.purchasing.refundMethod[refund])
            : t.confirmBodyNoPrice(vi.purchasing.refundMethod[refund])
        }
        confirmLabel={t.submit}
        onConfirm={() => void submit()}
        onCancel={() => setConfirm(false)}
      />
    </div>
  );
}

export function PurchaseReturnPage() {
  return (
    <RequirePermission perm="purchase.return">
      <PurchaseReturnContent />
    </RequirePermission>
  );
}
