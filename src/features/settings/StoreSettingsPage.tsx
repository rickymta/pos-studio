import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { RequirePermission } from '@/app/RequirePermission';
import { Field } from '@/components/Field';
import { btnPrimary, inputCls, inputErrCls } from '@/components/styles';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';

type StoreInfo = components['schemas']['StoreInfoDto'];
const t = vi.storeSettings;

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
      className="max-w-lg space-y-3 rounded-lg bg-white p-5 shadow-sm"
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

function StoreSettingsContent() {
  const api = useApi();
  const q = useQuery({
    queryKey: ['store-settings'],
    queryFn: () => api.get<StoreInfo>('/api/v1/settings/store'),
  });
  return (
    <div className="space-y-3 p-4">
      <h1 className="text-lg font-semibold">{t.title}</h1>
      {q.isPending && <p className="text-slate-500">{vi.catalog.common.loading}</p>}
      {q.isError && <p className="text-red-600">{vi.catalog.common.loadFailed}</p>}
      {q.data && <StoreForm info={q.data} />}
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
