import { useQuery, useQueryClient } from '@tanstack/react-query';
import { KeyRound, Lock, Pencil, Plus, ShieldOff } from 'lucide-react';
import { useState } from 'react';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { ApiError, errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { isOwnerRole, useActorScope, useRoles } from './rolesModel';
import type { ActorScope, Role, User } from './rolesModel';

const t = vi.users;
const PIN_RE = /^\d{4,6}$/;
const USERNAME_RE = /^[a-z0-9_.]{3,32}$/;

const validPassword = (p: string) => p.length >= 8 && [...p].length <= 128;

function RoleSelect({
  roles,
  scope,
  value,
  onChange,
}: {
  roles: Role[];
  scope: ActorScope;
  value: string;
  onChange: (id: string) => void;
}) {
  return (
    <select value={value} onChange={(e) => onChange(e.target.value)} className={inputCls}>
      <option value="" disabled>
        —
      </option>
      {roles.map((r) => {
        const allowed = scope.isOwner || (!isOwnerRole(r) && scope.covers(r.permissions));
        // Giữ vai trò hiện tại của người được sửa để ô chọn không trống dù không đổi được.
        if (!allowed && r.id !== value) return null;
        return (
          <option key={r.id} value={r.id} disabled={!allowed}>
            {r.name}
            {!allowed ? ` (${t.roleExceeds})` : ''}
          </option>
        );
      })}
    </select>
  );
}

function UserDialog({
  user,
  roles,
  scope,
  onClose,
}: {
  user: User | null;
  roles: Role[];
  scope: ActorScope;
  onClose: () => void;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const [username, setUsername] = useState(user?.username ?? '');
  const [displayName, setDisplayName] = useState(user?.display_name ?? '');
  const [roleId, setRoleId] = useState(user?.role_id ?? '');
  const [active, setActive] = useState(user?.active ?? true);
  const [password, setPassword] = useState('');
  const [pin, setPin] = useState('');
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);

  async function save() {
    const errs: Record<string, string> = {};
    if (!user) {
      if (!USERNAME_RE.test(username)) errs.username = t.errors.username;
      if (!validPassword(password)) errs.password = t.errors.password;
      if (pin !== '' && !PIN_RE.test(pin)) errs.pin = t.errors.pin;
    }
    if (displayName.trim() === '') errs.display_name = t.errors.displayName;
    if (roleId === '') errs.role_id = t.errors.role;
    setErrors(errs);
    if (Object.keys(errs).length > 0) return;
    setSaving(true);
    try {
      if (user) {
        await api.patch(`/api/v1/users/${user.id}`, {
          display_name: displayName.trim(),
          ...(roleId !== user.role_id ? { role_id: roleId } : {}),
          ...(active !== user.active ? { active } : {}),
        });
      } else {
        await api.post('/api/v1/users', {
          username,
          display_name: displayName.trim(),
          password,
          role_id: roleId,
          pin: pin === '' ? null : pin,
        });
      }
      void qc.invalidateQueries({ queryKey: ['users'] });
      void qc.invalidateQueries({ queryKey: ['me'] });
      toast.success(vi.catalog.common.saved);
      onClose();
    } catch (e) {
      const d =
        e instanceof ApiError ? (e.details as { field?: string; reason?: string }) : undefined;
      const shown = user
        ? ['display_name', 'role_id']
        : ['username', 'display_name', 'role_id', 'password', 'pin'];
      if (
        e instanceof ApiError &&
        e.code === 'VALIDATION_FAILED' &&
        d?.field &&
        shown.includes(d.field)
      ) {
        setErrors({ [d.field]: d.reason ?? e.message });
      } else toast.error(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }

  const cls = (k: string) => `${inputCls} ${errors[k] ? inputErrCls : ''}`;
  return (
    <Modal
      open
      onClose={onClose}
      title={user ? t.editTitle : t.newTitle}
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
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <Field label={t.username} error={errors.username} hint={user ? undefined : t.usernameHint}>
          <input
            autoFocus={!user}
            value={username}
            disabled={user !== null}
            autoComplete="off"
            onChange={(e) => setUsername(e.target.value)}
            className={cls('username')}
          />
        </Field>
        <Field label={t.displayName} error={errors.display_name}>
          <input
            autoFocus={user !== null}
            value={displayName}
            onChange={(e) => setDisplayName(e.target.value)}
            className={cls('display_name')}
          />
        </Field>
        <Field label={t.role} error={errors.role_id}>
          <RoleSelect roles={roles} scope={scope} value={roleId} onChange={setRoleId} />
        </Field>
        {user ? (
          <label className="flex items-center gap-2">
            <input type="checkbox" checked={active} onChange={(e) => setActive(e.target.checked)} />
            {t.active}
          </label>
        ) : (
          <>
            <Field label={t.password} error={errors.password} hint={t.passwordHint}>
              <input
                type="password"
                autoComplete="new-password"
                maxLength={128}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                className={cls('password')}
              />
            </Field>
            <Field label={t.pin} error={errors.pin} hint={t.pinHint}>
              <input
                inputMode="numeric"
                autoComplete="off"
                maxLength={6}
                value={pin}
                onChange={(e) => setPin(e.target.value.replace(/\D/g, ''))}
                className={cls('pin')}
              />
            </Field>
          </>
        )}
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}

/** Đặt lại mật khẩu hoặc đặt PIN mới cho một người dùng. */
function SecretDialog({
  user,
  kind,
  onClose,
}: {
  user: User;
  kind: 'password' | 'pin';
  onClose: () => void;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const [value, setValue] = useState('');
  const [error, setError] = useState<string>();
  const [saving, setSaving] = useState(false);
  const isPin = kind === 'pin';

  async function save() {
    if (isPin ? !PIN_RE.test(value) : !validPassword(value)) {
      setError(isPin ? t.errors.pin : t.errors.password);
      return;
    }
    setSaving(true);
    try {
      await api.put(
        `/api/v1/users/${user.id}/${kind}`,
        isPin ? { pin: value } : { password: value },
      );
      void qc.invalidateQueries({ queryKey: ['users'] });
      toast.success(vi.catalog.common.saved);
      onClose();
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
      title={`${isPin ? t.setPin : t.resetPassword}: ${user.display_name}`}
      widthClass="w-96"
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
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <Field
          label={isPin ? t.newPin : t.newPassword}
          error={error}
          hint={isPin ? undefined : t.passwordHint}
        >
          <input
            autoFocus
            type="password"
            autoComplete="new-password"
            maxLength={isPin ? 6 : 128}
            inputMode={isPin ? 'numeric' : undefined}
            value={value}
            onChange={(e) => setValue(isPin ? e.target.value.replace(/\D/g, '') : e.target.value)}
            className={`${inputCls} ${error ? inputErrCls : ''}`}
          />
        </Field>
      </form>
    </Modal>
  );
}

function UsersContent() {
  const api = useApi();
  const qc = useQueryClient();
  const selfId = useSession((s) => s.user?.id);
  const roles = useRoles();
  const scope = useActorScope(roles.data);
  const users = useQuery({
    queryKey: ['users'],
    queryFn: () => api.get<User[]>('/api/v1/users'),
  });
  const [dialog, setDialog] = useState<
    { type: 'edit'; user: User | null } | { type: 'password' | 'pin'; user: User } | null
  >(null);
  const [pinToRemove, setPinToRemove] = useState<User | null>(null);

  const roleById = new Map((roles.data ?? []).map((r) => [r.id, r]));
  // R18: người không phải chủ không được đụng tới người dùng thuộc vai trò chủ cửa hàng.
  const locked = (u: User) => !scope.isOwner && isOwnerRole(roleById.get(u.role_id));

  async function removePin(u: User) {
    setPinToRemove(null);
    try {
      await api.put(`/api/v1/users/${u.id}/pin`, { pin: null });
      toast.success(vi.catalog.common.saved);
      void qc.invalidateQueries({ queryKey: ['users'] });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  const th = 'px-3 py-2 text-left font-medium text-slate-600';
  const iconBtn = 'rounded p-1.5 text-slate-500 hover:bg-slate-100 disabled:opacity-40';
  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex items-center gap-3">
        <h1 className="mr-auto text-lg font-semibold">{t.title}</h1>
        <button
          type="button"
          disabled={!roles.data}
          onClick={() => setDialog({ type: 'edit', user: null })}
          className={`${btnPrimary} inline-flex items-center gap-1`}
        >
          <Plus size={14} />
          {t.add}
        </button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto rounded-lg bg-white shadow-sm">
        <table className="w-full border-collapse">
          <thead className="sticky top-0 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={th}>{t.displayName}</th>
              <th className={th}>{t.username}</th>
              <th className={th}>{t.role}</th>
              <th className={th}>{t.status}</th>
              <th className={th}>{t.pin}</th>
              <th className="w-36" />
            </tr>
          </thead>
          <tbody>
            {(users.data ?? []).map((u) => {
              const off = locked(u);
              const why = off ? t.ownerOnly : undefined;
              return (
                <tr key={u.id} className="border-b border-slate-100 hover:bg-slate-50">
                  <td className="px-3 py-2">
                    {u.display_name}
                    {u.id === selfId && (
                      <span className="ml-2 text-xs text-slate-400">{t.you}</span>
                    )}
                  </td>
                  <td className="px-3 py-2 font-mono text-xs">{u.username}</td>
                  <td className="px-3 py-2">{u.role_name}</td>
                  <td className="px-3 py-2">
                    <span className={u.active ? 'text-green-700' : 'text-slate-400'}>
                      {u.active ? t.active : t.locked}
                    </span>
                  </td>
                  <td className="px-3 py-2">{u.has_pin ? t.hasPin : t.noPin}</td>
                  <td className="px-3 py-1 text-right whitespace-nowrap">
                    <button
                      type="button"
                      aria-label={`${vi.catalog.common.edit}: ${u.display_name}`}
                      title={why}
                      disabled={off || !roles.data}
                      onClick={() => setDialog({ type: 'edit', user: u })}
                      className={iconBtn}
                    >
                      <Pencil size={14} />
                    </button>
                    <button
                      type="button"
                      aria-label={`${t.resetPassword}: ${u.display_name}`}
                      title={why}
                      disabled={off}
                      onClick={() => setDialog({ type: 'password', user: u })}
                      className={iconBtn}
                    >
                      <KeyRound size={14} />
                    </button>
                    <button
                      type="button"
                      aria-label={`${t.setPin}: ${u.display_name}`}
                      title={why}
                      disabled={off}
                      onClick={() => setDialog({ type: 'pin', user: u })}
                      className={iconBtn}
                    >
                      <Lock size={14} />
                    </button>
                    {u.has_pin && (
                      <button
                        type="button"
                        aria-label={`${t.removePin}: ${u.display_name}`}
                        title={why}
                        disabled={off}
                        onClick={() => setPinToRemove(u)}
                        className={`${iconBtn} text-red-600`}
                      >
                        <ShieldOff size={14} />
                      </button>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
        {users.isPending && <p className="p-4 text-slate-500">{vi.catalog.common.loading}</p>}
        {(users.isError || roles.isError) && (
          <p className="p-4 text-red-600">{vi.catalog.common.loadFailed}</p>
        )}
      </div>

      {dialog?.type === 'edit' && roles.data && (
        <UserDialog
          user={dialog.user}
          roles={roles.data}
          scope={scope}
          onClose={() => setDialog(null)}
        />
      )}
      {(dialog?.type === 'password' || dialog?.type === 'pin') && (
        <SecretDialog user={dialog.user} kind={dialog.type} onClose={() => setDialog(null)} />
      )}
      <ConfirmDialog
        open={pinToRemove !== null}
        title={pinToRemove ? t.removePinConfirm(pinToRemove.display_name) : ''}
        danger
        confirmLabel={vi.catalog.common.delete}
        onConfirm={() => pinToRemove && void removePin(pinToRemove)}
        onCancel={() => setPinToRemove(null)}
      />
    </div>
  );
}

export function UsersPage() {
  return (
    <RequirePermission perm="system.users">
      <UsersContent />
    </RequirePermission>
  );
}
