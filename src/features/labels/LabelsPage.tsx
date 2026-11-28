// Trang In tem (`/labels`, quyền `product.view`): chọn đơn vị + số tem (gõ / quét, từ phiếu nhập,
// từ form hàng), chọn mẫu khổ và nội dung, xem trước rồi in qua hộp thoại của hệ điều hành.
import { keepPreviousData, useQueries, useQuery, useQueryClient } from '@tanstack/react-query';
import { Barcode, Eye, Printer, Trash2 } from 'lucide-react';
import { useRef, useState } from 'react';
import { useSearchParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { printDocument } from '@/components/print/PrintRoot';
import { ProductPicker } from '@/components/ProductPicker';
import type { PickHit } from '@/components/ProductPicker';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { formatVnd } from '@/lib/format';
import { canPrintPage } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { MAX_LABELS, paginate, totalCopies } from './labelLayout';
import type { LabelContent } from './labelLayout';
import { LabelSheet } from './LabelSheet';
import type { LabelData } from './LabelSheet';
import { loadLabelPrefs, saveLabelPrefs } from './labelStore';
import type { LabelPrefs } from './labelStore';
import { CUSTOM_ID, pageCss, templateById, TEMPLATES } from './templates';
import type { CustomTemplate } from './templates';

const t = vi.labels;

type LabelItem = components['schemas']['LabelItemDto'];
type AssignResult = components['schemas']['AssignInternalDto'];
type Purchase = components['schemas']['PurchaseDto'];
type Product = components['schemas']['ProductDto'];
type Health = components['schemas']['HealthResponse'];

interface Row {
  key: number;
  unit_id: string;
  copies: number;
}

/** Số trang tối đa hiện ở Xem trước (bản in vẫn đủ trang). */
const PREVIEW_PAGES = 20;
const MAX_COPIES = 999;

const clampCopies = (n: number) =>
  Number.isFinite(n) ? Math.min(MAX_COPIES, Math.max(1, Math.round(n))) : 1;

/** Số tem theo dòng phiếu nhập: số lượng làm tròn lên (theo đơn vị của dòng). */
function rowsFromPurchase(p: Purchase): Omit<Row, 'key'>[] {
  return p.lines.map((l) => ({
    unit_id: l.unit_id,
    copies: clampCopies(Math.ceil(l.qty_milli / 1000)),
  }));
}

export function LabelsPage() {
  return (
    <RequirePermission perm="product.view">
      <LabelsLoader />
    </RequirePermission>
  );
}

/** Đọc `?purchase=` / `?unit=` rồi mới dựng trang với các dòng điền sẵn. */
function LabelsLoader() {
  const api = useApi();
  const [params] = useSearchParams();
  const purchaseId = params.get('purchase');
  const unitId = params.get('unit');
  const purchase = useQuery({
    queryKey: ['purchase', purchaseId],
    queryFn: () => api.get<Purchase>(`/api/v1/purchases/${purchaseId}`),
    enabled: purchaseId !== null,
    retry: false,
    staleTime: Infinity,
  });
  if (purchaseId !== null && purchase.isPending) {
    return <div className="p-6 text-slate-500">{vi.app.loading}</div>;
  }
  let initial: Omit<Row, 'key'>[] = [];
  let source: string | null = null;
  if (purchase.data) {
    initial = rowsFromPurchase(purchase.data);
    source = t.fromPurchase(purchase.data.code);
  } else if (unitId) {
    initial = [{ unit_id: unitId, copies: 1 }];
  }
  return (
    <LabelsEditor
      key={`${purchaseId ?? ''}|${unitId ?? ''}`}
      initial={initial}
      source={source}
      loadError={purchase.isError ? errorMessage(purchase.error) : null}
    />
  );
}

function LabelsEditor({
  initial,
  source,
  loadError,
}: {
  initial: Omit<Row, 'key'>[];
  source: string | null;
  loadError: string | null;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const canEdit = useSession((s) => s.can('product.edit'));
  const nextKey = useRef(initial.length + 1);
  const [rows, setRows] = useState<Row[]>(() => initial.map((r, i) => ({ ...r, key: i + 1 })));
  const [prefs, setPrefsState] = useState<LabelPrefs>(loadLabelPrefs);
  const [preview, setPreview] = useState(false);
  const [printing, setPrinting] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [skipped, setSkipped] = useState<string[]>([]);

  const setPrefs = (p: LabelPrefs) => {
    setPrefsState(p);
    saveLabelPrefs(p);
  };

  const unitIds = [...new Set(rows.map((r) => r.unit_id))];
  const items = useQuery({
    queryKey: ['label-items', unitIds],
    queryFn: () => api.post<LabelItem[]>('/api/v1/labels/items', { unit_ids: unitIds }),
    enabled: unitIds.length > 0,
    placeholderData: keepPreviousData,
  });
  const itemOf = new Map((items.data ?? []).map((i) => [i.unit_id, i]));

  const productIds = [...new Set([...itemOf.values()].map((i) => i.product_id))];
  const products = useQueries({
    queries: productIds.map((pid) => ({
      queryKey: ['product', pid],
      queryFn: () => api.get<Product>(`/api/v1/products/${pid}`),
    })),
  });
  const unitsOf = new Map<string, Product['units']>();
  for (const p of products) if (p.data) unitsOf.set(p.data.id, p.data.units);

  const health = useQuery({
    queryKey: ['health'],
    queryFn: () => api.get<Health>('/api/v1/health'),
  });
  const storeName = health.data?.store_name ?? '';

  const tpl = templateById(prefs.template_id, prefs.custom);
  const printable = rows.flatMap((r) => {
    const it = itemOf.get(r.unit_id);
    if (!it || it.is_weighed) return [];
    const data: LabelData = {
      name: it.product_name,
      unit_name: it.unit_name,
      sale_price: it.sale_price,
      sku: it.sku,
      barcode: it.barcode ?? null,
    };
    return [{ item: data, copies: r.copies }];
  });
  const total = totalCopies(printable);
  const tooMany = total > MAX_LABELS;
  const pages = tooMany ? [] : paginate(printable, tpl);
  const missing = rows.filter((r) => {
    const it = itemOf.get(r.unit_id);
    return it && !it.is_weighed && !it.barcode;
  });

  function addUnit(unitId: string) {
    setRows((prev) => {
      const found = prev.find((r) => r.unit_id === unitId);
      if (found) {
        return prev.map((r) => (r === found ? { ...r, copies: clampCopies(r.copies + 1) } : r));
      }
      return [...prev, { key: nextKey.current++, unit_id: unitId, copies: 1 }];
    });
  }

  async function pick(hit: PickHit) {
    if (hit.unit_id) {
      addUnit(hit.unit_id);
      return;
    }
    try {
      const product = await qc.fetchQuery({
        queryKey: ['product', hit.product_id],
        queryFn: () => api.get<Product>(`/api/v1/products/${hit.product_id}`),
      });
      const unit =
        product.units.find((u) => u.is_default_sale) ??
        product.units.find((u) => u.for_sale) ??
        product.units[0];
      if (unit) addUnit(unit.id);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  function patchRow(key: number, patch: Partial<Row>) {
    setRows((prev) => prev.map((r) => (r.key === key ? { ...r, ...patch } : r)));
  }

  async function generate() {
    setGenerating(true);
    setSkipped([]);
    try {
      const res = await api.post<AssignResult>('/api/v1/barcodes/internal', {
        unit_ids: [...new Set(missing.map((r) => r.unit_id))],
      });
      if (res.assigned.length > 0) toast.success(t.generated(res.assigned.length));
      setSkipped(
        res.skipped.map((s) => {
          const it = itemOf.get(s.unit_id);
          return `${it ? `${it.product_name} (${it.unit_name})` : s.unit_id}: ${s.reason}`;
        }),
      );
      await qc.invalidateQueries({ queryKey: ['label-items'] });
      void qc.invalidateQueries({ queryKey: ['product'] });
      void qc.invalidateQueries({ queryKey: ['products'] });
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setGenerating(false);
    }
  }

  async function print() {
    setPrinting(true);
    try {
      await printDocument({
        pageCss: pageCss(tpl),
        render: () => (
          <LabelSheet pages={pages} tpl={tpl} content={prefs.content} storeName={storeName} />
        ),
      });
    } catch (e) {
      const code = typeof e === 'string' ? e : '';
      const reason = (vi.print.errors as Record<string, string>)[code] ?? errorMessage(e);
      toast.error(`${t.printFailed}: ${reason}`);
    } finally {
      setPrinting(false);
    }
  }

  const previewScale = tpl.page.width_mm > 120 ? 0.6 : tpl.page.width_mm > 60 ? 1.3 : 1.8;
  const th = 'px-2 py-2 text-left font-medium text-slate-600';

  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="text-lg font-semibold">{t.title}</h1>
        {source && <span className="text-slate-500">{source}</span>}
      </div>
      {loadError && (
        <p role="alert" className="text-red-600">
          {loadError}
        </p>
      )}

      <div className="flex min-h-0 flex-1 flex-col gap-4 lg:flex-row">
        <section className="flex min-w-0 flex-1 flex-col gap-2">
          <div className="flex items-center gap-2">
            <ProductPicker mode="lookup" onPick={(h) => void pick(h)} className="max-w-md flex-1" />
            {rows.length > 0 && (
              <button type="button" className={btnSecondary} onClick={() => setRows([])}>
                {t.clear}
              </button>
            )}
          </div>
          <p className="text-slate-500">{t.addHint}</p>

          {missing.length > 0 && (
            <div
              role="status"
              className="flex flex-wrap items-center gap-3 rounded border border-amber-300 bg-amber-50 px-3 py-2 text-amber-800"
            >
              <span>{t.missingWarning(missing.length)}</span>
              {canEdit && (
                <button
                  type="button"
                  disabled={generating}
                  onClick={() => void generate()}
                  className={`${btnSecondary} inline-flex items-center gap-1`}
                >
                  <Barcode size={14} />
                  {generating ? t.generating : t.generate(missing.length)}
                </button>
              )}
            </div>
          )}
          {skipped.length > 0 && (
            <ul className="text-amber-800">
              {skipped.map((s) => (
                <li key={s}>{t.skipped(s)}</li>
              ))}
            </ul>
          )}

          <div className="min-h-0 flex-1 overflow-auto rounded border border-slate-200 bg-white">
            {rows.length === 0 ? (
              <p className="p-6 text-slate-500">{t.empty}</p>
            ) : (
              <table className="w-full min-w-[40rem] border-collapse">
                <thead className="sticky top-0 bg-slate-50">
                  <tr className="border-b border-slate-200">
                    <th className={th}>{t.product}</th>
                    <th className={th}>{t.unit}</th>
                    <th className={th}>{t.barcode}</th>
                    <th className={`${th} text-right`}>{t.price}</th>
                    <th className={`${th} w-24`}>{t.copies}</th>
                    <th className="w-10" />
                  </tr>
                </thead>
                <tbody>
                  {rows.map((r) => {
                    const it = itemOf.get(r.unit_id);
                    const units = it ? (unitsOf.get(it.product_id) ?? []) : [];
                    return (
                      <tr
                        key={r.key}
                        className={`border-b border-slate-100 ${it?.is_weighed ? 'text-slate-400' : ''}`}
                        data-row
                      >
                        <td className="px-2 py-1.5">
                          {it ? (
                            <>
                              <div>{it.product_name}</div>
                              <div className="text-xs text-slate-500">
                                {it.sku}
                                {!it.active && ` · ${t.inactive}`}
                              </div>
                              {it.is_weighed && (
                                <div className="text-xs text-amber-700">{t.weighedSkipped}</div>
                              )}
                            </>
                          ) : (
                            <span className="text-slate-400">
                              {items.isPending ? vi.app.loading : r.unit_id}
                            </span>
                          )}
                        </td>
                        <td className="px-2 py-1.5">
                          {units.length > 1 ? (
                            <select
                              aria-label={t.unit}
                              value={r.unit_id}
                              onChange={(e) => patchRow(r.key, { unit_id: e.target.value })}
                              className={`${inputCls} min-w-24`}
                            >
                              {units.map((u) => (
                                <option key={u.id} value={u.id}>
                                  {u.name}
                                </option>
                              ))}
                            </select>
                          ) : (
                            it?.unit_name
                          )}
                        </td>
                        <td className="px-2 py-1.5 font-mono text-xs">
                          {it &&
                            !it.is_weighed &&
                            (it.barcode ?? <span className="text-amber-700">{t.noBarcode}</span>)}
                        </td>
                        <td className="px-2 py-1.5 text-right">{it && formatVnd(it.sale_price)}</td>
                        <td className="px-2 py-1.5">
                          <input
                            type="number"
                            min={1}
                            max={MAX_COPIES}
                            aria-label={t.copies}
                            value={r.copies}
                            disabled={it?.is_weighed}
                            onChange={(e) =>
                              patchRow(r.key, { copies: clampCopies(Number(e.target.value)) })
                            }
                            className={inputCls}
                          />
                        </td>
                        <td className="px-1 py-1.5">
                          <button
                            type="button"
                            aria-label={t.remove}
                            title={t.remove}
                            onClick={() => setRows((prev) => prev.filter((x) => x.key !== r.key))}
                            className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
                          >
                            <Trash2 size={14} />
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            )}
          </div>
        </section>

        <aside className="flex w-full shrink-0 flex-col gap-3 lg:w-80">
          <Settings prefs={prefs} onChange={setPrefs} />
          <div className="rounded border border-slate-200 bg-white p-3">
            <p className="text-slate-600">{t.pageSize(tpl.page.width_mm, tpl.page.height_mm)}</p>
            {tooMany ? (
              <p role="alert" className="text-red-600">
                {t.tooMany(total, MAX_LABELS)}
              </p>
            ) : (
              <p className="font-medium">{t.total(total, pages.length)}</p>
            )}
            <div className="mt-2 flex gap-2">
              <button
                type="button"
                disabled={pages.length === 0}
                onClick={() => setPreview((v) => !v)}
                className={`${btnSecondary} inline-flex items-center gap-1`}
              >
                <Eye size={14} />
                {preview ? t.hidePreview : t.preview}
              </button>
              {canPrintPage() ? (
                <button
                  type="button"
                  disabled={pages.length === 0 || printing}
                  onClick={() => void print()}
                  className={`${btnPrimary} inline-flex items-center gap-1`}
                >
                  <Printer size={14} />
                  {printing ? t.printing : t.print}
                </button>
              ) : (
                <span className="text-slate-500">{t.printUnavailable}</span>
              )}
            </div>
          </div>
        </aside>
      </div>

      {preview && pages.length > 0 && (
        <section
          aria-label={t.preview}
          className="flex max-h-[50%] flex-wrap gap-3 overflow-auto rounded border border-slate-200 bg-slate-200 p-3"
        >
          <LabelSheet
            pages={pages.slice(0, PREVIEW_PAGES)}
            tpl={tpl}
            content={prefs.content}
            storeName={storeName}
            scale={previewScale}
            outline
          />
          {pages.length > PREVIEW_PAGES && (
            <p className="w-full text-slate-600">{t.previewMore(pages.length - PREVIEW_PAGES)}</p>
          )}
        </section>
      )}
    </div>
  );
}

function NumField({
  label,
  value,
  onChange,
  step = 0.1,
}: {
  label: string;
  value: number;
  onChange: (n: number) => void;
  step?: number;
}) {
  return (
    <label className="block">
      <span className="mb-0.5 block text-xs text-slate-600">{label}</span>
      <input
        type="number"
        step={step}
        value={value}
        onChange={(e) => onChange(Number(e.target.value))}
        className={inputCls}
      />
    </label>
  );
}

function Settings({ prefs, onChange }: { prefs: LabelPrefs; onChange: (p: LabelPrefs) => void }) {
  const setCustom = (patch: Partial<CustomTemplate>) =>
    onChange({ ...prefs, custom: { ...prefs.custom, ...patch } });
  const setContent = (k: keyof LabelContent, v: boolean) =>
    onChange({ ...prefs, content: { ...prefs.content, [k]: v } });
  const options = [
    ...TEMPLATES.map((x) => ({ id: x.id, name: x.name })),
    {
      id: CUSTOM_ID,
      name: t.templates[CUSTOM_ID] ?? CUSTOM_ID,
    },
  ];
  return (
    <div className="space-y-3 rounded border border-slate-200 bg-white p-3">
      <label className="block">
        <span className="mb-1 block font-medium">{t.template}</span>
        <select
          aria-label={t.template}
          value={prefs.template_id}
          onChange={(e) => onChange({ ...prefs, template_id: e.target.value })}
          className={inputCls}
        >
          {options.map((o) => (
            <option key={o.id} value={o.id}>
              {o.name}
            </option>
          ))}
        </select>
      </label>
      {prefs.template_id === CUSTOM_ID && (
        <div className="grid grid-cols-2 gap-2">
          <NumField
            label={t.custom.cols}
            value={prefs.custom.cols}
            step={1}
            onChange={(n) => setCustom({ cols: n })}
          />
          <NumField
            label={t.custom.width}
            value={prefs.custom.width_mm}
            onChange={(n) => setCustom({ width_mm: n })}
          />
          <NumField
            label={t.custom.height}
            value={prefs.custom.height_mm}
            onChange={(n) => setCustom({ height_mm: n })}
          />
          <NumField
            label={t.custom.gap}
            value={prefs.custom.gap_mm}
            onChange={(n) => setCustom({ gap_mm: n })}
          />
          <NumField
            label={t.custom.margin}
            value={prefs.custom.margin_mm}
            onChange={(n) => setCustom({ margin_mm: n })}
          />
        </div>
      )}
      <fieldset>
        <legend className="mb-1 font-medium">{t.content}</legend>
        {(Object.keys(t.contentItems) as (keyof LabelContent)[]).map((k) => (
          <label key={k} className="flex items-center gap-2 py-0.5">
            <input
              type="checkbox"
              checked={prefs.content[k]}
              onChange={(e) => setContent(k, e.target.checked)}
            />
            {t.contentItems[k]}
          </label>
        ))}
      </fieldset>
    </div>
  );
}
