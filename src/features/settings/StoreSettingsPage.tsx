import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Database } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { Field } from '@/components/Field';
import { btnPrimary, inputCls, inputErrCls } from '@/components/styles';
import type { ProductPage } from '@/features/catalog/productModel';
import { invalidateImported } from '@/features/import/importModel';
import type { ImportReport } from '@/features/import/importModel';
import { ImportSummary } from '@/features/import/ImportSummary';
import { useActorScope, useRoles } from '@/features/users/rolesModel';
import { ApiError, errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import type { PrinterConfig } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { PrinterSettingsSection } from './PrinterSettingsSection';
import { SalesSettingsSection } from './SalesSettingsSection';
import { ThisDeviceSection } from './ThisDeviceSection';
import type { SalesSettings } from './salesSettingsModel';

type StoreInfo = components['schemas']['StoreInfoDto'];
type InventorySettings = components['schemas']['InventorySettingsDto'];
const t = vi.storeSettings;
const cardCls = 'max-w-lg space-y-3 rounded-lg bg-white p-5 shadow-sm';

function StoreForm({ info }: { info: StoreInfo }) {
  const api = useApi();
  const qc = useQueryClient();
  const [name, setName] = useState(info.name);
  const [address, setAddress] = useState(info.address);
  const [phone, setPhone] = useState(info.phone);
  const [nameError, setNameError] = useState<string>();
  const [saving, setSaving] = useState(false);

  async function save() {
    if (name.trim() === '') {
      setNameError(t.errors.name);
      return;
    }
    setNameError(undefined);
    setSaving(true);
    try {
      await api.patch('/api/v1/settings/store', {
        name: name.trim(),
        address: address.trim(),
        phone: phone.trim(),
      });
      toast.success(vi.catalog.common.saved);
      void qc.invalidateQueries({ queryKey: ['store-settings'] });
      void qc.invalidateQueries({ queryKey: ['health'] });
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <form
      className={cardCls}
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <Field label={t.name} error={nameError}>
        <input
          value={name}
          onChange={(e) => setName(e.target.value)}
          className={`${inputCls} ${nameError ? inputErrCls : ''}`}
        />
      </Field>
      <Field label={t.address}>
        <input value={address} onChange={(e) => setAddress(e.target.value)} className={inputCls} />
      </Field>
      <Field label={t.phone}>
        <input value={phone} onChange={(e) => setPhone(e.target.value)} className={inputCls} />
      </Field>
      <button type="submit" disabled={saving} className={btnPrimary}>
        {vi.common.save}
      </button>
    </form>
  );
}

/** Số nguyên `1..=365` từ chuỗi người dùng gõ; sai thì `null`. */
function parseWarningDays(text: string): number | null {
  const s = text.trim();
  if (!/^\d+$/.test(s)) return null;
  const n = Number(s);
  return n >= 1 && n <= 365 ? n : null;
}

function InventoryForm({ initial }: { initial: InventorySettings }) {
  const api = useApi();
  const qc = useQueryClient();
  const [days, setDays] = useState(String(initial.expiry_warning_days));
  const [block, setBlock] = useState(initial.block_expired_sale);
  const [daysError, setDaysError] = useState<string>();
  const [saving, setSaving] = useState(false);

  async function save() {
    const n = parseWarningDays(days);
    if (n === null) {
      setDaysError(t.inventory.errors.expiryWarningDays);
      return;
    }
    setDaysError(undefined);
    setSaving(true);
    try {
      await api.put<InventorySettings>('/api/v1/settings/inventory', {
        expiry_warning_days: n,
        block_expired_sale: block,
      });
      toast.success(vi.catalog.common.saved);
      void qc.invalidateQueries({ queryKey: ['inventory-settings'] });
      // Danh sách / trạng thái sắp hết hạn tính theo ngưỡng này.
      void qc.invalidateQueries({ queryKey: ['stock'] });
      void qc.invalidateQueries({ queryKey: ['stock-lots'] });
    } catch (e) {
      const d =
        e instanceof ApiError
          ? (e.details as { field?: string; reason?: string } | undefined)
          : undefined;
      if (
        e instanceof ApiError &&
        e.code === 'VALIDATION_FAILED' &&
        d?.field === 'expiry_warning_days'
      ) {
        setDaysError(d.reason ?? e.message);
      } else toast.error(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <form
      className={cardCls}
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <Field
        label={t.inventory.expiryWarningDays}
        error={daysError}
        hint={t.inventory.expiryWarningDaysHint}
      >
        <input
          inputMode="numeric"
          value={days}
          onChange={(e) => setDays(e.target.value)}
          className={`${inputCls} w-32 ${daysError ? inputErrCls : ''}`}
        />
      </Field>
      <label className="flex cursor-pointer items-center gap-2">
        <input type="checkbox" checked={block} onChange={(e) => setBlock(e.target.checked)} />
        {t.inventory.blockExpiredSale}
      </label>
      <button type="submit" disabled={saving} className={btnPrimary}>
        {vi.common.save}
      </button>
    </form>
  );
}

function SampleData() {
  const api = useApi();
  const qc = useQueryClient();
  const [confirming, setConfirming] = useState(false);
  const [loading, setLoading] = useState(false);
  const [result, setResult] = useState<ImportReport | null>(null);
  const products = useQuery({
    queryKey: ['products', { limit: 1 }],
    queryFn: () => api.get<ProductPage>('/api/v1/products', { limit: 1 }),
  });
  const hasProducts = (products.data?.items.length ?? 0) > 0;

  async function load() {
    setConfirming(false);
    setLoading(true);
    try {
      const r = await api.post<ImportReport>('/api/v1/imports/sample');
      setResult(r);
      invalidateImported(qc);
      if (r.ok) toast.success(t.sample.loaded);
      else toast.error(r.errors[0]?.message ?? vi.error.unknown);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setLoading(false);
    }
  }

  return (
    <div className={cardCls}>
      <p className="text-slate-600">{t.sample.desc}</p>
      <button
        type="button"
        disabled={!products.isSuccess || hasProducts || loading}
        onClick={() => setConfirming(true)}
        className={`${btnPrimary} inline-flex items-center gap-1`}
      >
        <Database size={14} />
        {t.sample.load}
      </button>
      {hasProducts && !result && <p className="text-slate-500">{t.sample.hasProducts}</p>}
      {products.isError && <p className="text-red-600">{vi.catalog.common.loadFailed}</p>}
      {result && <ImportSummary counts={result.counts} title={t.sample.result} />}
      <ConfirmDialog
        open={confirming}
        title={t.sample.confirmTitle}
        body={t.sample.confirmBody}
        confirmLabel={t.sample.confirm}
        onConfirm={() => void load()}
        onCancel={() => setConfirming(false)}
      />
    </div>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="space-y-2">
      <h2 className="font-semibold">{title}</h2>
      {children}
    </section>
  );
}

function StoreSettingsContent() {
  const api = useApi();
  const canSeeRoles = useSession((s) => s.can('system.users'));
  const q = useQuery({
    queryKey: ['store-settings'],
    queryFn: () => api.get<StoreInfo>('/api/v1/settings/store'),
  });
  const inv = useQuery({
    queryKey: ['inventory-settings'],
    queryFn: () => api.get<InventorySettings>('/api/v1/settings/inventory'),
  });
  // Cùng khoá với màn bán hàng (PaymentDialog) để lưu xong POS thấy ngay.
  const sales = useQuery({
    queryKey: ['sales-settings'],
    queryFn: () => api.get<SalesSettings>('/api/v1/settings/sales'),
  });
  const printer = useQuery({
    queryKey: ['printer-config'],
    queryFn: () => api.get<PrinterConfig>('/api/v1/settings/printer'),
  });
  // Chủ cửa hàng có mọi quyền nên luôn xem được danh sách vai trò; máy chủ vẫn kiểm lại.
  const roles = useRoles(canSeeRoles);
  const { isOwner } = useActorScope(roles.data);
  return (
    <div className="space-y-5 p-4">
      <h1 className="text-lg font-semibold">{t.title}</h1>
      {q.isPending && <p className="text-slate-500">{vi.catalog.common.loading}</p>}
      {q.isError && <p className="text-red-600">{vi.catalog.common.loadFailed}</p>}
      {q.data && <StoreForm info={q.data} />}

      <Section title={t.inventory.title}>
        {inv.isPending && <p className="text-slate-500">{vi.catalog.common.loading}</p>}
        {inv.isError && <p className="text-red-600">{vi.catalog.common.loadFailed}</p>}
        {inv.data && <InventoryForm initial={inv.data} />}
      </Section>

      <Section title={t.sales.title}>
        {sales.isPending && <p className="text-slate-500">{vi.catalog.common.loading}</p>}
        {sales.isError && <p className="text-red-600">{vi.catalog.common.loadFailed}</p>}
        {sales.data && <SalesSettingsSection initial={sales.data} />}
      </Section>

      <Section title={t.printer.title}>
        {printer.isPending && <p className="text-slate-500">{vi.catalog.common.loading}</p>}
        {printer.isError && <p className="text-red-600">{vi.catalog.common.loadFailed}</p>}
        {printer.data && (
          <PrinterSettingsSection
            initial={printer.data}
            store={q.data}
            receipt={sales.data?.receipt}
          />
        )}
      </Section>

      <Section title={vi.thisDevice.title}>
        <ThisDeviceSection />
      </Section>

      {isOwner && (
        <Section title={t.sample.title}>
          <SampleData />
        </Section>
      )}
    </div>
  );
}

export function StoreSettingsPage() {
  return (
    <RequirePermission perm="system.settings">
      <StoreSettingsContent />
    </RequirePermission>
  );
}
