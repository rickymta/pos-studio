import { useQueryClient } from '@tanstack/react-query';
import { Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import {
  DISCOUNT_KEY,
  groupPermissions,
  isOwnerRole,
  usePermissionInfos,
  useRoles,
} from './rolesModel';
import type { ActorScope, PermissionInfo, Role } from './rolesModel';
import { useActorScope } from './rolesModel';

const t = vi.roles;

type Draft = Record<string, number | null>;

function toDraft(role: Role): Draft {
  return Object.fromEntries(role.permissions.map((g) => [g.permission, g.value ?? null]));
}

function NewRoleDialog({
  onClose,
  onCreated,
}: {
  onClose: () => void;
  onCreated: (r: Role) => void;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const [name, setName] = useState('');
  const [error, setError] = useState<string>();
  const [saving, setSaving] = useState(false);

  async function create() {
    if (name.trim() === '') {
      setError(t.errors.name);
      return;
    }
    setSaving(true);
    try {
      const role = await api.post<Role>('/api/v1/roles', { name: name.trim(), permissions: [] });
      await qc.invalidateQueries({ queryKey: ['roles'] });
      toast.success(vi.catalog.common.saved);
      onCreated(role);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={t.newTitle}
      widthClass="w-96"
      footer={
        <>
          <button type="button" onClick={onClose} className={btnSecondary}>
            {vi.common.cancel}
          </button>
          <button
            type="button"
            onClick={() => void create()}
            disabled={saving}
            className={btnPrimary}
          >
            {vi.common.save}
          </button>
        </>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        <Field label={t.name} error={error}>
          <input
            autoFocus
            value={name}
            onChange={(e) => setName(e.target.value)}
            className={`${inputCls} ${error ? inputErrCls : ''}`}
          />
        </Field>
      </form>
    </Modal>
  );
}

function RoleEditor({
  role,
  perms,
  scope,
  isSelf,
  onDeleted,
}: {
  role: Role;
  perms: PermissionInfo[];
  scope: ActorScope;
  isSelf: boolean;
  onDeleted: () => void;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const owner = isOwnerRole(role);
  const exceeds = !owner && !scope.covers(role.permissions);
  const readOnly = owner || exceeds;
  const [name, setName] = useState(role.name);
  const [draft, setDraft] = useState<Draft>(() => toDraft(role));
  const [errors, setErrors] = useState<{ name?: string; discount?: string }>({});
  const [saving, setSaving] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);

  const isChecked = (key: string) => owner || key in draft;
  const toggle = (key: string, on: boolean) =>
    setDraft((d) => {
      const next = { ...d };
      if (on) next[key] = key === DISCOUNT_KEY ? 0 : null;
      else delete next[key];
      return next;
    });

  async function save() {
    const errs: typeof errors = {};
    if (name.trim() === '') errs.name = t.errors.name;
    if (DISCOUNT_KEY in draft) {
      const v = draft[DISCOUNT_KEY];
      if (v === null || v === undefined || !Number.isInteger(v) || v < 0 || v > 100) {
        errs.discount = t.errors.discount;
      } else if (scope.discountCap !== undefined && v > scope.discountCap) {
        errs.discount = t.errors.discountCap(scope.discountCap);
      }
    }
    setErrors(errs);
    if (errs.name || errs.discount) return;
    setSaving(true);
    try {
      await api.patch(`/api/v1/roles/${role.id}`, {
        name: name.trim(),
        permissions: Object.entries(draft).map(([permission, value]) =>
          permission === DISCOUNT_KEY ? { permission, value } : { permission },
        ),
      });
      toast.success(vi.catalog.common.saved);
      await qc.invalidateQueries({ queryKey: ['roles'] });
      void qc.invalidateQueries({ queryKey: ['me'] });
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }

  async function remove() {
    setConfirmDelete(false);
    try {
      await api.del(`/api/v1/roles/${role.id}`);
      toast.success(vi.catalog.common.deleted);
      await qc.invalidateQueries({ queryKey: ['roles'] });
      onDeleted();
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <div className="flex items-end gap-3">
        <Field label={t.name} error={errors.name} className="w-72">
          <input
            value={name}
            disabled={readOnly}
            onChange={(e) => setName(e.target.value)}
            className={`${inputCls} ${errors.name ? inputErrCls : ''}`}
          />
        </Field>
        <div className="ml-auto flex gap-2">
          {!role.is_builtin && (
            <button
              type="button"
              onClick={() => setConfirmDelete(true)}
              className={`${btnSecondary} inline-flex items-center gap-1 text-red-600`}
            >
              <Trash2 size={14} />
              {vi.catalog.common.delete}
            </button>
          )}
          {!readOnly && (
            <button
              type="button"
              onClick={() => void save()}
              disabled={saving}
              className={btnPrimary}
            >
              {vi.common.save}
            </button>
          )}
        </div>
      </div>
      {owner && <p className="text-slate-500">{t.readOnly}</p>}
      {exceeds && <p className="text-amber-700">{t.exceeds}</p>}
      {!readOnly && isSelf && <p className="text-amber-700">{t.selfWarning}</p>}

      <div className="min-h-0 flex-1 space-y-4 overflow-auto rounded-lg bg-white p-4 shadow-sm">
        {groupPermissions(perms).map((g) => (
          <section key={g.title}>
            <h3 className="mb-1 font-medium text-slate-700">{g.title}</h3>
            <div className="grid grid-cols-2 gap-x-6 gap-y-1">
              {g.items.map((p) => {
                const checked = isChecked(p.key);
                const disabled = readOnly || !scope.canGrant(p.key);
                return (
                  <div key={p.key} className="flex items-center gap-2">
                    <label className="flex items-center gap-2">
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={disabled}
                        onChange={(e) => toggle(p.key, e.target.checked)}
                      />
                      <span className={disabled && !readOnly ? 'text-slate-400' : ''}>
                        {p.label}
                      </span>
                    </label>
                    {p.key === DISCOUNT_KEY && checked && !owner && (
                      <>
                        <input
                          type="number"
                          min={0}
                          max={100}
                          aria-label={t.discountMax}
                          placeholder={t.discountMax}
                          value={draft[DISCOUNT_KEY] ?? ''}
                          disabled={readOnly}
                          onChange={(e) =>
                            setDraft((d) => ({
                              ...d,
                              [DISCOUNT_KEY]: e.target.value === '' ? null : Number(e.target.value),
                            }))
                          }
                          className={`${inputCls} w-20 ${errors.discount ? inputErrCls : ''}`}
                        />
                        <span className="text-slate-500">%</span>
                        {errors.discount && (
                          <span role="alert" className="text-red-600">
                            {errors.discount}
                          </span>
                        )}
                      </>
                    )}
                  </div>
                );
              })}
            </div>
          </section>
        ))}
      </div>

      <ConfirmDialog
        open={confirmDelete}
        title={t.deleteConfirm(role.name)}
        danger
        confirmLabel={vi.catalog.common.delete}
        onConfirm={() => void remove()}
        onCancel={() => setConfirmDelete(false)}
      />
    </div>
  );
}

function RolesContent() {
  const roles = useRoles();
  const perms = usePermissionInfos();
  const scope = useActorScope(roles.data);
  const selfRoleId = useSession((s) => s.user?.role_id);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const selected = roles.data?.find((r) => r.id === selectedId);

  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex items-center gap-3">
        <h1 className="mr-auto text-lg font-semibold">{t.title}</h1>
        <button
          type="button"
          onClick={() => setAdding(true)}
          className={`${btnPrimary} inline-flex items-center gap-1`}
        >
          <Plus size={14} />
          {t.add}
        </button>
      </div>
      {(roles.isPending || perms.isPending) && (
        <p className="text-slate-500">{vi.catalog.common.loading}</p>
      )}
      {(roles.isError || perms.isError) && (
        <p className="text-red-600">{vi.catalog.common.loadFailed}</p>
      )}
      {roles.data && perms.data && (
        <div className="flex min-h-0 flex-1 gap-4">
          <ul className="w-60 shrink-0 space-y-1 overflow-auto" aria-label={t.title}>
            {roles.data.map((r) => (
              <li key={r.id}>
                <button
                  type="button"
                  onClick={() => setSelectedId(r.id)}
                  aria-current={r.id === selectedId}
                  className={`flex w-full items-center justify-between rounded px-3 py-2 text-left ${
                    r.id === selectedId
                      ? 'bg-blue-50 font-medium text-blue-700'
                      : 'bg-white hover:bg-slate-50'
                  }`}
                >
                  <span>{r.name}</span>
                  {r.is_builtin && <span className="text-xs text-slate-400">{t.builtin}</span>}
                </button>
              </li>
            ))}
          </ul>
          {selected ? (
            <RoleEditor
              key={selected.id}
              role={selected}
              perms={perms.data}
              scope={scope}
              isSelf={selected.id === selfRoleId}
              onDeleted={() => setSelectedId(null)}
            />
          ) : (
            <p className="text-slate-500">{t.pickRole}</p>
          )}
        </div>
      )}
      {adding && (
        <NewRoleDialog
          onClose={() => setAdding(false)}
          onCreated={(r) => {
            setAdding(false);
            setSelectedId(r.id);
          }}
        />
      )}
    </div>
  );
}

export function RolesPage() {
  return (
    <RequirePermission perm="system.users">
      <RolesContent />
    </RequirePermission>
  );
}
