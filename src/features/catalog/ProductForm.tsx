import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Switch, Tabs } from 'radix-ui';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { MilliInput } from '@/components/NumberInputs';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { LedgerTab } from '@/features/stock/LedgerTab';
import { LotsTab } from '@/features/stock/LotsTab';
import { useBarcodeScanner } from '@/hooks/useBarcodeScanner';
import { ApiError, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { flattenCategories } from './categoryTree';
import { ImagesTab } from './ImagesTab';
import {
  emptyDraft,
  isDirty,
  renameBaseUnit,
  toDraft,
  toRequest,
  validateInfo,
} from './productModel';
import type { Category, Industry, Product, ProductDraft } from './productModel';
import { UnitsEditor } from './UnitsEditor';
import type { DuplicateBarcodeInfo } from './UnitsEditor';
import { validateUnits } from './unitsModel';
import type { UnitDraft } from './unitsModel';

const t = vi.catalog.form;

export type ProductTab = 'info' | 'units' | 'images' | 'lots' | 'ledger';
type TabId = ProductTab;

export interface ProductFormProps {
  /** Vắng = tạo mới. */
  productId?: string;
  /** Mã vạch điền sẵn vào đơn vị cơ bản khi tạo mới (từ máy quét). */
  initialBarcode?: string;
  /** Thẻ mở sẵn với hàng đã có (vd. "Tồn theo lô" khi mở từ màn tồn kho). */
  initialTab?: ProductTab;
  onClose: () => void;
  onOpenProduct: (id: string) => void;
}

/** Trường lỗi của server → thẻ chứa nó. */
const unitFields = new Set(['units', 'barcodes']);

function Toggle({
  label,
  checked,
  onChange,
}: {
  label: string;
  checked: boolean;
  onChange: (v: boolean) => void;
}) {
  return (
    <label className="flex cursor-pointer items-center gap-2">
      <Switch.Root
        checked={checked}
        onCheckedChange={onChange}
        className="relative h-5 w-9 rounded-full bg-slate-300 transition data-[disabled]:opacity-50 data-[state=checked]:bg-blue-600"
      >
        <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white shadow transition data-[state=checked]:translate-x-[18px]" />
      </Switch.Root>
      {label}
    </label>
  );
}

function CategorySelect({
  value,
  onChange,
  industries,
  categories,
}: {
  value: string;
  onChange: (v: string) => void;
  industries: Industry[];
  categories: Category[];
}) {
  return (
    <select
      aria-label={t.category}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      className={inputCls}
    >
      <option value="">{t.noCategory}</option>
      {[...industries]
        .sort((a, b) => a.sort - b.sort || a.name.localeCompare(b.name, 'vi'))
        .map((ind) => (
          <optgroup key={ind.id} label={ind.name}>
            {flattenCategories(categories.filter((c) => c.industry_id === ind.id)).map(
              ({ category, depth }) => (
                <option key={category.id} value={category.id}>
                  {`${'— '.repeat(depth)}${category.name}`}
                </option>
              ),
            )}
          </optgroup>
        ))}
    </select>
  );
}

interface BodyProps extends ProductFormProps {
  product?: Product;
  initialTab: TabId;
  onSaved: (p: Product, created: boolean) => void;
}

function ProductFormBody({
  product,
  initialBarcode,
  initialTab,
  onClose,
  onOpenProduct,
  onSaved,
}: BodyProps) {
  const api = useApi();
  const qc = useQueryClient();
  const canEdit = useSession((s) => s.can('product.edit'));
  const canViewCost = useSession((s) => s.can('product.view_cost'));
  const canEditPrice = useSession((s) => s.can('product.edit_price'));
  const isNew = product === undefined;
  const restricted = !isNew && !canEditPrice;

  const industries = useQuery({
    queryKey: ['industries'],
    queryFn: () => api.get<Industry[]>('/api/v1/industries'),
  });
  const categories = useQuery({
    queryKey: ['categories'],
    queryFn: () => api.get<Category[]>('/api/v1/categories'),
  });

  const [base, setBase] = useState<ProductDraft>(() =>
    product ? toDraft(product) : emptyDraft(initialBarcode),
  );
  const [draft, setDraft] = useState<ProductDraft>(base);
  const [tab, setTab] = useState<TabId>(initialTab);
  const [submitted, setSubmitted] = useState(false);
  const [serverErrors, setServerErrors] = useState<Record<string, string>>({});
  const [duplicate, setDuplicate] = useState<DuplicateBarcodeInfo | null>(null);
  const [saving, setSaving] = useState(false);
  const [pendingLeave, setPendingLeave] = useState<(() => void) | null>(null);
  const [focusedUnit, setFocusedUnit] = useState<string | null>(null);

  const dirty = isDirty(draft, base);

  const infoErrors = validateInfo(draft);
  const unitErrors = validateUnits(draft.units, draft.base_unit);
  const errors: Record<string, string> = {
    ...(submitted ? { ...infoErrors, ...unitErrors } : {}),
    ...serverErrors,
  };
  const unitTabHasError = Object.keys(errors).some((k) => k === 'units' || k.includes('.'));
  const infoTabHasError = Object.keys(errors).some((k) => k !== 'units' && !k.includes('.'));

  function setField<K extends keyof ProductDraft>(k: K, v: ProductDraft[K]) {
    setDraft((d) => ({ ...d, [k]: v }));
    clearServerError(k);
  }

  function clearServerError(k: string) {
    setServerErrors((e) => {
      if (!(k in e)) return e;
      const rest = { ...e };
      delete rest[k];
      return rest;
    });
  }

  function setUnits(units: UnitDraft[]) {
    setDraft((d) => ({ ...d, units }));
    setDuplicate(null);
    clearServerError('units');
  }

  // Mã nội bộ chỉ được giữ chỗ ở máy chính; nó vào hàng khi bấm Lưu như mã nhập tay.
  const [generatingKey, setGeneratingKey] = useState<string | null>(null);
  async function generateBarcode(key: string) {
    setGeneratingKey(key);
    try {
      const { barcode } = await api.post<{ barcode: string }>('/api/v1/barcodes/internal/next');
      setDraft((d) => ({
        ...d,
        units: d.units.map((u) =>
          u.key === key && u.barcodes.length === 0 ? { ...u, barcodes: [barcode] } : u,
        ),
      }));
      setDuplicate(null);
      clearServerError('units');
    } catch (e) {
      toast.error(reasonMessage(e));
    } finally {
      setGeneratingKey(null);
    }
  }

  // Máy quét chỉ nhận khi con trỏ đang ở một ô mã vạch.
  useBarcodeScanner(
    (code) =>
      setDraft((d) => ({
        ...d,
        units: d.units.map((u) =>
          u.key === focusedUnit && !u.barcodes.includes(code)
            ? { ...u, barcodes: [...u.barcodes, code] }
            : u,
        ),
      })),
    { enabled: focusedUnit !== null },
  );

  function attemptLeave(next: () => void) {
    if (dirty) setPendingLeave(() => next);
    else next();
  }

  function showServerError(e: unknown) {
    if (!(e instanceof ApiError)) {
      toast.error(vi.error.unknown);
      return;
    }
    const d = (e.details ?? {}) as Record<string, unknown>;
    if (e.code === 'DUPLICATE_BARCODE' && typeof d.barcode === 'string') {
      setDuplicate({
        barcode: d.barcode,
        product_id: String(d.product_id ?? ''),
        product_name: String(d.product_name ?? ''),
      });
      setTab('units');
    } else if (e.code === 'DUPLICATE_SKU') {
      setServerErrors({ sku: t.errors.duplicateSku });
      setTab('info');
    } else if (e.code === 'DUPLICATE_SCALE_PLU') {
      setServerErrors({ scale_plu: t.errors.duplicatePlu });
      setTab('info');
    } else if (e.code === 'VALIDATION_FAILED' && typeof d.field === 'string') {
      const reason = typeof d.reason === 'string' ? d.reason : e.message;
      const field = d.field === 'barcodes' ? 'units' : d.field;
      setServerErrors({ [field]: reason });
      setTab(unitFields.has(d.field) ? 'units' : 'info');
    } else {
      toast.error(e.message || t.saveFailed);
    }
  }

  async function save() {
    if (!canEdit || saving) return;
    setSubmitted(true);
    if (Object.keys(infoErrors).length > 0) {
      setTab('info');
      return;
    }
    if (Object.keys(unitErrors).length > 0) {
      setTab('units');
      return;
    }
    setSaving(true);
    setServerErrors({});
    setDuplicate(null);
    try {
      const body = toRequest(draft, canViewCost);
      const dto = isNew
        ? await api.post<Product>('/api/v1/products', body)
        : await api.put<Product>(`/api/v1/products/${product.id}`, body);
      qc.setQueryData(['product', dto.id], dto);
      void qc.invalidateQueries({ queryKey: ['products'] });
      void qc.invalidateQueries({ queryKey: ['product', dto.id] });
      if (isNew) toast.success(t.createdAddImages);
      else {
        toast.success(vi.catalog.common.saved);
        const next = toDraft(dto);
        setBase(next);
        setDraft(next);
        setSubmitted(false);
      }
      onSaved(dto, isNew);
    } catch (e) {
      showServerError(e);
    } finally {
      setSaving(false);
    }
  }

  const title = isNew ? t.newTitle : `${t.editTitle}: ${product.name}`;
  const tabCls = (hasError: boolean) =>
    `border-b-2 px-4 py-2 data-[state=active]:border-blue-600 data-[state=active]:font-medium data-[state=active]:text-blue-700 data-[state=inactive]:border-transparent ${
      hasError ? 'text-red-600' : ''
    }`;
  const err = (k: string) => errors[k];
  const inputFor = (k: string) => `${inputCls} ${err(k) ? inputErrCls : ''}`;

  let infoPane: ReactNode = (
    <div className="grid grid-cols-2 gap-x-6 gap-y-4">
      <Field label={t.sku} error={err('sku')} hint={t.skuHint}>
        <input
          value={draft.sku}
          onChange={(e) => setField('sku', e.target.value)}
          className={inputFor('sku')}
        />
      </Field>
      <Field label={t.name} error={err('name')}>
        <input
          value={draft.name}
          onChange={(e) => setField('name', e.target.value)}
          className={inputFor('name')}
          autoFocus={isNew}
        />
      </Field>
      <Field label={t.category} error={err('category_id')}>
        <CategorySelect
          value={draft.category_id}
          onChange={(v) => setField('category_id', v)}
          industries={industries.data ?? []}
          categories={categories.data ?? []}
        />
      </Field>
      <Field label={t.brand} error={err('brand')}>
        <input
          value={draft.brand}
          onChange={(e) => setField('brand', e.target.value)}
          className={inputFor('brand')}
        />
      </Field>
      <Field label={t.baseUnit} error={err('base_unit')}>
        <input
          value={draft.base_unit}
          onChange={(e) => {
            const name = e.target.value;
            setDraft((d) => ({ ...d, base_unit: name, units: renameBaseUnit(d.units, name) }));
          }}
          className={inputFor('base_unit')}
        />
      </Field>
      <Field label={t.minStock} error={err('min_stock_milli')}>
        <MilliInput
          value={draft.min_stock_milli}
          onChange={(n) => setField('min_stock_milli', n)}
          invalid={!!err('min_stock_milli')}
          className="text-left"
        />
      </Field>
      <div className="space-y-3">
        <Toggle
          label={t.trackLot}
          checked={draft.track_lot}
          onChange={(v) => setField('track_lot', v)}
        />
        <Toggle
          label={t.weighed}
          checked={draft.is_weighed}
          onChange={(v) => setField('is_weighed', v)}
        />
        <Toggle label={t.active} checked={draft.active} onChange={(v) => setField('active', v)} />
      </div>
      {draft.is_weighed ? (
        <Field label={t.scalePlu} error={err('scale_plu')} hint={t.scalePluHint}>
          <input
            value={draft.scale_plu}
            inputMode="numeric"
            onChange={(e) => setField('scale_plu', e.target.value)}
            className={inputFor('scale_plu')}
          />
        </Field>
      ) : (
        <div />
      )}
      <Field label={t.description} error={err('description')} className="col-span-2">
        <textarea
          rows={3}
          value={draft.description}
          onChange={(e) => setField('description', e.target.value)}
          className={inputFor('description')}
        />
      </Field>
    </div>
  );
  if (!canEdit) infoPane = <fieldset disabled>{infoPane}</fieldset>;

  return (
    <>
      <Modal
        open
        onClose={() => attemptLeave(onClose)}
        title={title}
        widthClass="w-[76rem]"
        onKeyDown={(e) => {
          if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
            e.preventDefault();
            void save();
          }
        }}
        footer={
          <>
            <button type="button" onClick={() => attemptLeave(onClose)} className={btnSecondary}>
              {vi.common.cancel}
            </button>
            {canEdit && (
              <button
                type="button"
                onClick={() => void save()}
                disabled={saving}
                className={btnPrimary}
              >
                {vi.common.save}
              </button>
            )}
          </>
        }
      >
        <Tabs.Root value={tab} onValueChange={(v) => setTab(v as TabId)}>
          <Tabs.List className="mb-4 flex border-b border-slate-200">
            <Tabs.Trigger value="info" className={tabCls(infoTabHasError)}>
              {t.tabInfo}
            </Tabs.Trigger>
            <Tabs.Trigger value="units" className={tabCls(unitTabHasError || duplicate !== null)}>
              {t.tabUnits}
            </Tabs.Trigger>
            <Tabs.Trigger value="images" className={tabCls(false)}>
              {t.tabImages}
            </Tabs.Trigger>
            {product && (
              <>
                <Tabs.Trigger value="lots" className={tabCls(false)}>
                  {t.tabLots}
                </Tabs.Trigger>
                <Tabs.Trigger value="ledger" className={tabCls(false)}>
                  {t.tabLedger}
                </Tabs.Trigger>
              </>
            )}
          </Tabs.List>
          <Tabs.Content value="info">{infoPane}</Tabs.Content>
          <Tabs.Content value="units">
            <fieldset disabled={!canEdit} className="min-w-0">
              <UnitsEditor
                units={draft.units}
                baseUnit={draft.base_unit}
                onChange={setUnits}
                errors={errors}
                duplicate={duplicate}
                onOpenProduct={(id) => attemptLeave(() => onOpenProduct(id))}
                canViewCost={canViewCost}
                restricted={restricted}
                onBarcodeFocus={setFocusedUnit}
                onGenerateBarcode={canEdit && !draft.is_weighed ? generateBarcode : undefined}
                generatingKey={generatingKey}
                onPrintLabel={
                  product && !draft.is_weighed
                    ? (unitId) =>
                        attemptLeave(() => {
                          window.location.hash = `#/labels?unit=${encodeURIComponent(unitId)}`;
                        })
                    : undefined
                }
              />
            </fieldset>
          </Tabs.Content>
          <Tabs.Content value="images">
            {product ? (
              <ImagesTab product={product} canEdit={canEdit} />
            ) : (
              <p className="text-slate-500">{vi.catalog.images.saveFirst}</p>
            )}
          </Tabs.Content>
          {product && (
            <>
              <Tabs.Content value="lots">
                <LotsTab product={product} />
              </Tabs.Content>
              <Tabs.Content value="ledger">
                <LedgerTab product={product} />
              </Tabs.Content>
            </>
          )}
        </Tabs.Root>
      </Modal>
      <ConfirmDialog
        open={pendingLeave !== null}
        title={vi.catalog.common.discardTitle}
        body={vi.catalog.common.discardBody}
        confirmLabel={vi.catalog.common.discard}
        cancelLabel={vi.catalog.common.keepEditing}
        danger
        onConfirm={() => {
          const go = pendingLeave;
          setPendingLeave(null);
          go?.();
        }}
        onCancel={() => setPendingLeave(null)}
      />
    </>
  );
}

/** Form tạo/sửa hàng hoá dạng hộp thoại: thẻ Thông tin, Đơn vị & giá, Ảnh. */
export function ProductForm(props: ProductFormProps) {
  const api = useApi();
  const [id, setId] = useState(props.productId);
  const [created, setCreated] = useState(false);
  const q = useQuery({
    queryKey: ['product', id],
    queryFn: () => api.get<Product>(`/api/v1/products/${id}`),
    enabled: id !== undefined,
  });

  if (id !== undefined && !q.data) {
    return (
      <Modal open onClose={props.onClose} title={vi.catalog.common.loading}>
        {q.isError ? (
          <div className="space-y-3">
            <p className="text-red-600">{vi.catalog.common.loadFailed}</p>
            <button type="button" className={btnSecondary} onClick={() => void q.refetch()}>
              {vi.common.retry}
            </button>
          </div>
        ) : (
          <p className="text-slate-500">{vi.catalog.common.loading}</p>
        )}
      </Modal>
    );
  }

  return (
    <ProductFormBody
      key={id ?? 'new'}
      {...props}
      product={id !== undefined ? q.data : undefined}
      initialTab={created ? 'images' : id !== undefined ? (props.initialTab ?? 'info') : 'info'}
      onSaved={(p, isCreated) => {
        if (isCreated) {
          setCreated(true);
          setId(p.id);
        }
      }}
    />
  );
}
