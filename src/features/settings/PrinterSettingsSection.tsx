import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Field } from '@/components/Field';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { printErrorMessage } from '@/features/pos/printing';
import { ApiError, errorMessage, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { canPrint, listPrinters, openCashDrawer, printTest, receiptPreview } from '@/lib/native';
import type { Paper, PrinterConfig, ReceiptData } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';

type PrinterKind = components['schemas']['PrinterKindDto'];
type StoreInfo = components['schemas']['StoreInfoDto'];
type ReceiptSettings = components['schemas']['ReceiptSettingsDto'];

const t = vi.storeSettings.printer;
const KINDS: PrinterKind[] = ['none', 'network', 'system'];
const PAPERS: Paper[] = ['mm58', 'mm80'];

/** Hoá đơn mẫu cho ảnh xem trước (thông tin cửa hàng và lời chào thật nếu đã tải được). */
function sampleReceipt(store?: StoreInfo, receipt?: ReceiptSettings): ReceiptData {
  const s = t.sample;
  return {
    cancelled: false,
    cashier_name: s.cashier,
    code: 'HD000000',
    created_at: new Date().toISOString(),
    customer_name: null,
    customer_phone: null,
    store_name: store?.name ?? vi.app.name,
    store_address: store?.address ?? '',
    store_phone: store?.phone ?? '',
    lines: [
      {
        name: s.line1,
        unit_name: s.unit1,
        qty_milli: 2000,
        unit_price: 8000,
        discount: 0,
        line_total: 16000,
      },
      {
        name: s.line2,
        unit_name: s.unit2,
        qty_milli: 5000,
        unit_price: 4500,
        discount: 2500,
        line_total: 20000,
      },
    ],
    subtotal: 36000,
    discount: 0,
    total: 36000,
    paid_cash: 50000,
    paid_transfer: 0,
    change_amount: 14000,
    debt_amount: 0,
    footer: receipt?.footer ?? '',
    show_barcode: receipt?.show_barcode ?? true,
    transfer_qr: null,
    logo: (receipt?.show_logo ?? true) ? (store?.logo_png ?? null) : null,
  };
}

/**
 * "Máy in của thiết bị này": cấu hình lưu ở máy chính theo token thiết bị (S11); in thử, mở két
 * và xem trước chỉ chạy trong ứng dụng desktop.
 */
export function PrinterSettingsSection({
  initial,
  store,
  receipt,
}: {
  initial: PrinterConfig;
  store?: StoreInfo;
  receipt?: ReceiptSettings;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const desktop = canPrint();
  const [cfg, setCfg] = useState<PrinterConfig>(initial);
  const [errors, setErrors] = useState<Partial<Record<string, string>>>({});
  const [saving, setSaving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [preview, setPreview] = useState<string | null>(null);
  const set = <K extends keyof PrinterConfig>(k: K, v: PrinterConfig[K]) =>
    setCfg((c) => ({ ...c, [k]: v }));
  const printers = useQuery({
    queryKey: ['os-printers'],
    queryFn: listPrinters,
    enabled: desktop && cfg.kind === 'system',
    staleTime: 60_000,
  });
  const names = printers.data ?? [];

  /** Cấu hình đang nhập (đã bỏ khoảng trắng); sai thì báo lỗi trên ô và trả `null`. */
  function current(): PrinterConfig | null {
    const c = { ...cfg, address: cfg.address.trim(), system_name: cfg.system_name.trim() };
    const errs: Record<string, string> = {};
    if (c.kind === 'network' && c.address === '') errs.address = t.errors.address;
    if (c.kind === 'system' && c.system_name === '') errs.system_name = t.errors.systemName;
    if (!(c.copies >= 1 && c.copies <= 3)) errs.copies = t.errors.copies;
    setErrors(errs);
    return Object.keys(errs).length > 0 ? null : c;
  }

  async function save() {
    const c = current();
    if (!c) return;
    setSaving(true);
    try {
      const saved = await api.put<PrinterConfig>('/api/v1/settings/printer', c);
      qc.setQueryData(['printer-config'], saved);
      setCfg(saved);
      toast.success(t.saved);
    } catch (e) {
      const d =
        e instanceof ApiError && e.code === 'VALIDATION_FAILED'
          ? (e.details as { field?: string; reason?: string } | undefined)
          : undefined;
      if (d?.field) setErrors({ [d.field]: reasonMessage(e) });
      else toast.error(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }

  async function run(action: (c: PrinterConfig) => Promise<void>, done: string) {
    const c = current();
    if (!c) return;
    setBusy(true);
    try {
      await action(c);
      toast.success(done);
    } catch (e) {
      toast.error(printErrorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  async function showPreview() {
    setBusy(true);
    try {
      const png = await receiptPreview(sampleReceipt(store, receipt), cfg.paper);
      setPreview(`data:image/png;base64,${png}`);
    } catch (e) {
      toast.error(printErrorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const hasPrinter = cfg.kind !== 'none';
  return (
    <form
      aria-label={t.title}
      className="max-w-lg space-y-3 rounded-lg bg-white p-5 shadow-sm"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      {!desktop && (
        <p role="note" className="rounded bg-amber-50 px-3 py-2 text-amber-800">
          {t.onlyDesktop}
        </p>
      )}
      <Field label={t.kind}>
        <select
          value={cfg.kind}
          onChange={(e) => set('kind', e.target.value as PrinterKind)}
          className={inputCls}
        >
          {KINDS.map((k) => (
            <option key={k} value={k}>
              {t.kinds[k]}
            </option>
          ))}
        </select>
      </Field>
      {cfg.kind === 'network' && (
        <Field label={t.address} error={errors.address} hint={t.addressHint}>
          <input
            value={cfg.address}
            placeholder="192.168.1.50:9100"
            onChange={(e) => set('address', e.target.value)}
            className={`${inputCls} font-mono ${errors.address ? inputErrCls : ''}`}
          />
        </Field>
      )}
      {cfg.kind === 'system' && (
        <Field label={t.systemName} error={errors.system_name}>
          {names.length > 0 ? (
            <select
              value={cfg.system_name}
              onChange={(e) => set('system_name', e.target.value)}
              className={`${inputCls} ${errors.system_name ? inputErrCls : ''}`}
            >
              <option value="">—</option>
              {[...new Set([...names, ...(cfg.system_name ? [cfg.system_name] : [])])].map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </select>
          ) : (
            <input
              value={cfg.system_name}
              onChange={(e) => set('system_name', e.target.value)}
              className={`${inputCls} ${errors.system_name ? inputErrCls : ''}`}
            />
          )}
        </Field>
      )}
      {hasPrinter && (
        <>
          <div className="grid grid-cols-2 gap-3">
            <Field label={t.paper}>
              <select
                value={cfg.paper}
                onChange={(e) => {
                  set('paper', e.target.value as Paper);
                  setPreview(null);
                }}
                className={inputCls}
              >
                {PAPERS.map((p) => (
                  <option key={p} value={p}>
                    {t.papers[p]}
                  </option>
                ))}
              </select>
            </Field>
            <Field label={t.copies} error={errors.copies}>
              <select
                value={cfg.copies}
                onChange={(e) => set('copies', Number(e.target.value))}
                className={inputCls}
              >
                {[1, 2, 3].map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </select>
            </Field>
          </div>
          <label className="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={cfg.auto_print}
              onChange={(e) => set('auto_print', e.target.checked)}
            />
            {t.autoPrint}
          </label>
          <label className="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={cfg.open_drawer}
              onChange={(e) => set('open_drawer', e.target.checked)}
            />
            {t.openDrawer}
          </label>
        </>
      )}
      <div className="flex flex-wrap gap-2">
        <button type="submit" disabled={saving} className={btnPrimary}>
          {vi.common.save}
        </button>
        <button
          type="button"
          className={btnSecondary}
          disabled={!desktop || !hasPrinter || busy}
          onClick={() => void run(printTest, t.tested)}
        >
          {t.test}
        </button>
        <button
          type="button"
          className={btnSecondary}
          disabled={!desktop || !hasPrinter || busy}
          onClick={() => void run(openCashDrawer, t.drawerOpened)}
        >
          {t.drawer}
        </button>
        <button
          type="button"
          className={btnSecondary}
          disabled={!desktop || busy}
          onClick={() => void showPreview()}
        >
          {t.preview}
        </button>
      </div>
      {preview && (
        <img
          src={preview}
          alt={t.previewAlt}
          className="max-h-[32rem] border border-slate-200 bg-white"
        />
      )}
    </form>
  );
}
