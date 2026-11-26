import { useInfiniteQuery, useQueryClient } from '@tanstack/react-query';
import { Pencil, Plus, Search, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { ApiError, errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import type { Supplier, SupplierPage } from './productModel';

const t = vi.catalog.suppliers;
const PAGE_SIZE = 50;

interface SupplierDraft {
  code: string;
  name: string;
  phone: string;
  address: string;
  tax_code: string;
  note: string;
}

function toDraft(s?: Supplier): SupplierDraft {
  return {
    code: s?.code ?? '',
    name: s?.name ?? '',
    phone: s?.phone ?? '',
    address: s?.address ?? '',
    tax_code: s?.tax_code ?? '',
    note: s?.note ?? '',
  };
}

function SupplierDialog({ supplier, onClose }: { supplier: Supplier | null; onClose: () => void }) {
  const api = useApi();
  const qc = useQueryClient();
  const [draft, setDraft] = useState(() => toDraft(supplier ?? undefined));
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const set = (k: keyof SupplierDraft, v: string) => setDraft((d) => ({ ...d, [k]: v }));

  async function save() {
    if (draft.name.trim() === '') {
      setErrors({ name: vi.catalog.common.required });
      return;
    }
    setSaving(true);
    setErrors({});
    const common = {
      name: draft.name.trim(),
      phone: draft.phone.trim(),
      address: draft.address.trim(),
      note: draft.note.trim(),
      tax_code: draft.tax_code.trim() || null,
    };
    try {
      if (supplier) await api.patch(`/api/v1/suppliers/${supplier.id}`, common);
      else await api.post('/api/v1/suppliers', { ...common, code: draft.code.trim() || null });
      void qc.invalidateQueries({ queryKey: ['suppliers'] });
      toast.success(vi.catalog.common.saved);
      onClose();
    } catch (e) {
      const d =
        e instanceof ApiError
          ? (e.details as { field?: string; reason?: string } | undefined)
          : undefined;
      if (e instanceof ApiError && e.code === 'VALIDATION_FAILED' && d?.field) {
        setErrors({ [d.field]: d.reason ?? e.message });
      } else toast.error(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }

  const f = (k: keyof SupplierDraft) => `${inputCls} ${errors[k] ? inputErrCls : ''}`;
  return (
    <Modal
      open
      onClose={onClose}
      title={supplier ? t.editTitle : t.newTitle}
      onKeyDown={(e) => {
        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
          e.preventDefault();
          void save();
        }
      }}
      footer={
        <>
          <button type="button" onClick={onClose} className={btnSecondary}>
            {vi.common.cancel}
          </button>
          <button
            type="button"
            onClick={() => void save()}
            disabled={saving}
            className={btnPrimary}
          >
            {vi.common.save}
          </button>
        </>
      }
    >
      <form
        className="grid grid-cols-2 gap-x-4 gap-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <Field label={t.code} error={errors.code} hint={supplier ? undefined : t.codeHint}>
          <input
            value={draft.code}
            disabled={supplier !== null}
            onChange={(e) => set('code', e.target.value)}
            className={f('code')}
          />
        </Field>
        <Field label={t.name} error={errors.name}>
          <input
            autoFocus
            value={draft.name}
            onChange={(e) => set('name', e.target.value)}
            className={f('name')}
          />
        </Field>
        <Field label={t.phone} error={errors.phone}>
          <input
            value={draft.phone}
            onChange={(e) => set('phone', e.target.value)}
            className={f('phone')}
          />
        </Field>
        <Field label={t.taxCode} error={errors.tax_code}>
          <input
            value={draft.tax_code}
            onChange={(e) => set('tax_code', e.target.value)}
            className={f('tax_code')}
          />
        </Field>
        <Field label={t.address} error={errors.address} className="col-span-2">
          <input
            value={draft.address}
            onChange={(e) => set('address', e.target.value)}
            className={f('address')}
          />
        </Field>
        <Field label={t.note} error={errors.note} className="col-span-2">
          <textarea
            rows={2}
            value={draft.note}
            onChange={(e) => set('note', e.target.value)}
            className={f('note')}
          />
        </Field>
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}

function SuppliersContent() {
  const api = useApi();
  const qc = useQueryClient();
  const canEdit = useSession((s) => s.can('partner.edit'));
  const [search, setSearch] = useState('');
  const q = useDebouncedValue(search.trim(), 250);
  const [dialog, setDialog] = useState<{ supplier: Supplier | null } | null>(null);
  const [toDelete, setToDelete] = useState<Supplier | null>(null);

  const list = useInfiniteQuery({
    queryKey: ['suppliers', q],
    queryFn: ({ pageParam }) =>
      api.get<SupplierPage>('/api/v1/suppliers', { q, cursor: pageParam, limit: PAGE_SIZE }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (p) => p.next_cursor ?? undefined,
  });
  const rows = list.data?.pages.flatMap((p) => p.items) ?? [];

  async function remove(s: Supplier) {
    setToDelete(null);
    try {
      await api.del(`/api/v1/suppliers/${s.id}`);
      toast.success(vi.catalog.common.deleted);
      void qc.invalidateQueries({ queryKey: ['suppliers'] });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  const th = 'px-3 py-2 text-left font-medium text-slate-600';
  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex items-center gap-3">
        <h1 className="mr-auto text-lg font-semibold">{t.title}</h1>
        <div className="relative w-80">
          <Search size={14} className="absolute top-2.5 left-2.5 text-slate-400" />
          <input
            type="search"
            aria-label={vi.catalog.common.search}
            placeholder={t.searchPlaceholder}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            className={`${inputCls} pl-8`}
          />
        </div>
        {canEdit && (
          <button
            type="button"
            onClick={() => setDialog({ supplier: null })}
            className={`${btnPrimary} inline-flex items-center gap-1`}
          >
            <Plus size={14} />
            {t.add}
          </button>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-28`}>{t.code}</th>
              <th className={th}>{t.name}</th>
              <th className={`${th} w-36`}>{t.phone}</th>
              <th className={th}>{t.address}</th>
              <th className={`${th} w-32`}>{t.taxCode}</th>
              <th className={`${th} w-32 text-right`}>{t.debt}</th>
              <th className="w-20" />
            </tr>
          </thead>
          <tbody>
            {rows.map((s) => (
              <tr key={s.id} className="border-b border-slate-100 hover:bg-slate-50">
                <td className="px-3 py-2 font-mono text-xs">{s.code}</td>
                <td className="px-3 py-2">{s.name}</td>
                <td className="px-3 py-2">{s.phone}</td>
                <td className="px-3 py-2">{s.address}</td>
                <td className="px-3 py-2">{s.tax_code}</td>
                <td className="px-3 py-2 text-right">
                  {s.debt_balance == null ? '—' : formatVnd(s.debt_balance)}
                </td>
                <td className="px-3 py-1 text-right">
                  {canEdit && (
                    <>
                      <button
                        type="button"
                        aria-label={`${vi.catalog.common.edit}: ${s.name}`}
                        onClick={() => setDialog({ supplier: s })}
                        className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
                      >
                        <Pencil size={14} />
                      </button>
                      <button
                        type="button"
                        aria-label={`${vi.catalog.common.delete}: ${s.name}`}
                        onClick={() => setToDelete(s)}
                        className="rounded p-1.5 text-red-600 hover:bg-red-50"
                      >
                        <Trash2 size={14} />
                      </button>
                    </>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {list.isPending && <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>}
        {list.isError && <p className="p-4 text-red-600">{vi.catalog.common.loadFailed}</p>}
        {!list.isPending && !list.isError && rows.length === 0 && (
          <p className="p-4 text-slate-500">{vi.catalog.common.empty}</p>
        )}
        {list.hasNextPage && (
          <div className="p-3 text-center">
            <button
              type="button"
              onClick={() => void list.fetchNextPage()}
              disabled={list.isFetchingNextPage}
              className={btnSecondary}
            >
              {vi.catalog.common.loadMore}
            </button>
          </div>
        )}
      </div>

      {dialog && <SupplierDialog supplier={dialog.supplier} onClose={() => setDialog(null)} />}
      <ConfirmDialog
        open={toDelete !== null}
        title={toDelete ? t.deleteConfirm(toDelete.name) : ''}
        danger
        confirmLabel={vi.catalog.common.delete}
        onConfirm={() => toDelete && void remove(toDelete)}
        onCancel={() => setToDelete(null)}
      />
    </div>
  );
}

export function SuppliersPage() {
  return (
    <RequirePermission perm="partner.view">
      <SuppliersContent />
    </RequirePermission>
  );
}
