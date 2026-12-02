import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { Field } from '@/components/Field';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { ApiError, errorMessage, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { formatQty, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { BANKS, bankByBin } from './banks';
import {
  formFromSettings,
  parseScale,
  scaleFromForm,
  toAccountName,
  validateSales,
} from './salesSettingsModel';
import type { SalesErrors, SalesForm, SalesSettings, ScaleValueKind } from './salesSettingsModel';

type SaleLookup = components['schemas']['SaleLookupDto'];

const t = vi.storeSettings.sales;
const OTHER_BANK = 'other';

function Sub({ title, children }: { title: string; children: ReactNode }) {
  return (
    <fieldset className="space-y-3 border-t border-slate-100 pt-3 first:border-t-0 first:pt-0">
      <legend className="font-medium text-slate-700">{title}</legend>
      {children}
    </fieldset>
  );
}

function ScaleTest({ form }: { form: SalesForm }) {
  const api = useApi();
  const canLookup = useSession((s) => s.can('sale.sell'));
  const [code, setCode] = useState('');
  const [found, setFound] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const scale = scaleFromForm(form);
  const c = code.trim();
  const preview = scale && c !== '' ? parseScale(c, scale) : null;
  let text = '';
  if (preview?.kind === 'not_scale') text = t.scale.notScale;
  else if (preview?.kind === 'bad_check') text = t.scale.badCheck;
  else if (preview?.kind === 'weight')
    text = t.scale.parsedWeight(preview.plu, formatQty(preview.qtyMilli, 'kg'));
  else if (preview?.kind === 'price')
    text = t.scale.parsedPrice(preview.plu, formatVnd(preview.amount));
  const ok = preview?.kind === 'weight' || preview?.kind === 'price';

  async function lookup() {
    setBusy(true);
    setFound(null);
    try {
      const r = await api.get<SaleLookup>('/api/v1/sales/lookup', { code: c });
      const qty = r.scale ? formatQty(r.scale.qty_milli, r.base_unit) : r.unit.name;
      setFound(t.scale.found(r.name, qty));
    } catch (e) {
      setFound(reasonMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="space-y-1">
      <span className="block text-slate-600">{t.scale.test}</span>
      <div className="flex gap-2">
        <input
          aria-label={t.scale.test}
          inputMode="numeric"
          placeholder={t.scale.testPlaceholder}
          value={code}
          onChange={(e) => {
            setCode(e.target.value);
            setFound(null);
          }}
          className={`${inputCls} w-56 font-mono`}
        />
        {canLookup && (
          <button
            type="button"
            className={btnSecondary}
            disabled={c === '' || busy}
            title={t.scale.lookupHint}
            onClick={() => void lookup()}
          >
            {t.scale.lookup}
          </button>
        )}
      </div>
      {text && (
        <p data-testid="scale-preview" className={ok ? 'text-emerald-700' : 'text-amber-700'}>
          {text}
        </p>
      )}
      {found && <p className="text-slate-700">{found}</p>}
    </div>
  );
}

/** Phần "Bán hàng" của Cài đặt: bán vượt tồn, mã cân, VietQR, hoá đơn in (một lần Lưu). */
export function SalesSettingsSection({ initial }: { initial: SalesSettings }) {
  const api = useApi();
  const qc = useQueryClient();
  const [form, setForm] = useState<SalesForm>(() => formFromSettings(initial));
  const [errors, setErrors] = useState<SalesErrors>({});
  const [saving, setSaving] = useState(false);
  const set = <K extends keyof SalesForm>(k: K, v: SalesForm[K]) =>
    setForm((f) => ({ ...f, [k]: v }));
  const err = (field: string) => errors[field];
  const cls = (field: string, extra = '') =>
    `${inputCls} ${extra} ${errors[field] ? inputErrCls : ''}`;
  const bank = bankByBin(form.bankBin);
  const bankValue = bank ? bank.bin : form.bankBin.trim() === '' ? '' : OTHER_BANK;

  async function save() {
    const { errors: errs, dto } = validateSales(form, {
      ...t.scale.errors,
      ...t.vietqr.errors,
      footer: t.receipt.errors.footer,
    });
    setErrors(errs);
    if (!dto) return;
    setSaving(true);
    try {
      const saved = await api.put<SalesSettings>('/api/v1/settings/sales', dto);
      qc.setQueryData(['sales-settings'], saved);
      setForm(formFromSettings(saved));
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

  return (
    <form
      aria-label={t.title}
      className="max-w-lg space-y-4 rounded-lg bg-white p-5 shadow-sm"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <Sub title={t.beyondStock}>
        <label className="flex cursor-pointer items-center gap-2">
          <input
            type="checkbox"
            checked={form.allowBeyondStock}
            onChange={(e) => set('allowBeyondStock', e.target.checked)}
          />
          {t.allowBeyondStock}
        </label>
        <p className="text-slate-500">{t.allowBeyondStockHint}</p>
      </Sub>

      <Sub title={t.scale.title}>
        <label className="flex cursor-pointer items-center gap-2">
          <input
            type="checkbox"
            checked={form.scaleEnabled}
            onChange={(e) => set('scaleEnabled', e.target.checked)}
          />
          {t.scale.enabled}
        </label>
        <Field label={t.scale.prefixes} error={err('scale.prefixes')} hint={t.scale.prefixesHint}>
          <input
            value={form.prefixes}
            onChange={(e) => set('prefixes', e.target.value)}
            className={cls('scale.prefixes')}
          />
        </Field>
        <Field
          label={t.scale.internalPrefix}
          error={err('internal_prefix')}
          hint={t.scale.internalPrefixHint}
        >
          <input
            inputMode="numeric"
            value={form.internalPrefix}
            onChange={(e) => set('internalPrefix', e.target.value)}
            className={cls('internal_prefix', 'w-24')}
          />
        </Field>
        <div className="grid grid-cols-3 gap-3">
          <Field label={t.scale.pluLen} error={err('scale.plu_len')}>
            <input
              inputMode="numeric"
              value={form.pluLen}
              onChange={(e) => set('pluLen', e.target.value)}
              className={cls('scale.plu_len')}
            />
          </Field>
          <Field label={t.scale.valueKind}>
            <select
              value={form.valueKind}
              onChange={(e) => set('valueKind', e.target.value as ScaleValueKind)}
              className={inputCls}
            >
              {(['weight', 'price'] as const).map((k) => (
                <option key={k} value={k}>
                  {t.scale.valueKinds[k]}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t.scale.decimals} error={err('scale.value_decimals')}>
            <input
              inputMode="numeric"
              value={form.decimals}
              onChange={(e) => set('decimals', e.target.value)}
              className={cls('scale.value_decimals')}
            />
          </Field>
        </div>
        <ScaleTest form={form} />
      </Sub>

      <Sub title={t.vietqr.title}>
        <p className="text-slate-500">{t.vietqr.hint}</p>
        <div className="grid grid-cols-[1fr_8rem] gap-3">
          <Field label={t.vietqr.bank}>
            <select
              value={bankValue}
              onChange={(e) => {
                const v = e.target.value;
                if (v === OTHER_BANK) {
                  if (bank) set('bankBin', '');
                } else set('bankBin', v);
              }}
              className={inputCls}
            >
              <option value="">—</option>
              {BANKS.map((b) => (
                <option key={b.bin} value={b.bin}>
                  {b.name}
                </option>
              ))}
              <option value={OTHER_BANK}>{t.vietqr.otherBank}</option>
            </select>
          </Field>
          <Field label={t.vietqr.bin} error={err('vietqr.bank_bin')}>
            <input
              inputMode="numeric"
              maxLength={6}
              value={form.bankBin}
              onChange={(e) => set('bankBin', e.target.value)}
              className={cls('vietqr.bank_bin', 'font-mono')}
            />
          </Field>
        </div>
        <Field label={t.vietqr.accountNo} error={err('vietqr.account_no')}>
          <input
            value={form.accountNo}
            maxLength={19}
            onChange={(e) => set('accountNo', e.target.value.toUpperCase())}
            className={cls('vietqr.account_no', 'font-mono')}
          />
        </Field>
        <Field
          label={t.vietqr.accountName}
          error={err('vietqr.account_name')}
          hint={t.vietqr.accountNameHint}
        >
          <input
            value={form.accountName}
            maxLength={50}
            onChange={(e) => set('accountName', e.target.value)}
            // Đổi về in hoa không dấu khi rời ô (đổi ngay lúc gõ sẽ phá bộ gõ Telex).
            onBlur={(e) => set('accountName', toAccountName(e.target.value))}
            className={cls('vietqr.account_name')}
          />
        </Field>
      </Sub>

      <Sub title={t.receipt.title}>
        <Field label={t.receipt.footer} error={err('receipt.footer')}>
          <input
            value={form.footer}
            maxLength={200}
            onChange={(e) => set('footer', e.target.value)}
            className={cls('receipt.footer')}
          />
        </Field>
        <label className="flex cursor-pointer items-center gap-2">
          <input
            type="checkbox"
            checked={form.showBarcode}
            onChange={(e) => set('showBarcode', e.target.checked)}
          />
          {t.receipt.showBarcode}
        </label>
        <label className="flex cursor-pointer items-center gap-2">
          <input
            type="checkbox"
            checked={form.showTransferQr}
            onChange={(e) => set('showTransferQr', e.target.checked)}
          />
          {t.receipt.showTransferQr}
        </label>
        <label className="flex cursor-pointer items-center gap-2">
          <input
            type="checkbox"
            checked={form.showLogo}
            onChange={(e) => set('showLogo', e.target.checked)}
          />
          {t.receipt.showLogo}
        </label>
      </Sub>

      <button type="submit" disabled={saving} className={btnPrimary}>
        {vi.common.save}
      </button>
    </form>
  );
}
