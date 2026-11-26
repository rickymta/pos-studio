import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Check, Pencil, Plus, Trash2, X } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { btnSecondary, inputCls } from '@/components/styles';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { flattenCategories } from './categoryTree';
import type { Category, Industry } from './productModel';

const t = vi.catalog.groups;

/** Ô nhập tên một dòng; Enter lưu, Esc bỏ. */
function NameInput({
  initial = '',
  onSubmit,
  onCancel,
  placeholder,
}: {
  initial?: string;
  onSubmit: (name: string) => void;
  onCancel: () => void;
  placeholder?: string;
}) {
  const [text, setText] = useState(initial);
  const submit = () => {
    const name = text.trim();
    if (name === '') onCancel();
    else onSubmit(name);
  };
  return (
    <div className="flex flex-1 items-center gap-1">
      <input
        autoFocus
        value={text}
        placeholder={placeholder ?? t.namePlaceholder}
        aria-label={t.namePlaceholder}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') submit();
          else if (e.key === 'Escape') {
            e.stopPropagation();
            onCancel();
          }
        }}
        className={inputCls}
      />
      <button
        type="button"
        aria-label={vi.common.save}
        onClick={submit}
        className="rounded p-1.5 text-emerald-600 hover:bg-emerald-50"
      >
        <Check size={14} />
      </button>
      <button
        type="button"
        aria-label={vi.common.cancel}
        onClick={onCancel}
        className="rounded p-1.5 text-slate-500 hover:bg-slate-100"
      >
        <X size={14} />
      </button>
    </div>
  );
}

function IconButton({
  label,
  onClick,
  children,
  danger,
}: {
  label: string;
  onClick: () => void;
  children: ReactNode;
  danger?: boolean;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onClick}
      className={`rounded p-1.5 ${danger ? 'text-red-600 hover:bg-red-50' : 'text-slate-500 hover:bg-slate-100'}`}
    >
      {children}
    </button>
  );
}

type Editing = { kind: 'rename'; id: string } | { kind: 'child'; parentId: string | null } | null;

function GroupsContent() {
  const api = useApi();
  const qc = useQueryClient();
  const canEdit = useSession((s) => s.can('product.edit'));
  const [selected, setSelected] = useState<string | null>(null);
  const [addingIndustry, setAddingIndustry] = useState(false);
  const [editingIndustry, setEditingIndustry] = useState<string | null>(null);
  const [editing, setEditing] = useState<Editing>(null);
  const [confirm, setConfirm] = useState<{ title: string; run: () => void } | null>(null);

  const industriesQ = useQuery({
    queryKey: ['industries'],
    queryFn: () => api.get<Industry[]>('/api/v1/industries'),
  });
  const categoriesQ = useQuery({
    queryKey: ['categories'],
    queryFn: () => api.get<Category[]>('/api/v1/categories'),
  });

  const industries = [...(industriesQ.data ?? [])].sort(
    (a, b) => a.sort - b.sort || a.name.localeCompare(b.name, 'vi'),
  );
  const industryId = selected ?? industries[0]?.id ?? null;
  const nodes = flattenCategories(
    (categoriesQ.data ?? []).filter((c) => c.industry_id === industryId),
  );

  const run = useMutation({
    mutationFn: (fn: () => Promise<unknown>) => fn(),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['industries'] });
      void qc.invalidateQueries({ queryKey: ['categories'] });
      void qc.invalidateQueries({ queryKey: ['products'] });
    },
    onError: (e) => toast.error(errorMessage(e)),
  });

  const addIndustry = (name: string) => {
    setAddingIndustry(false);
    run.mutate(async () => {
      const created = await api.post<Industry>('/api/v1/industries', { name });
      setSelected(created.id);
    });
  };
  const renameIndustry = (id: string, name: string) => {
    setEditingIndustry(null);
    run.mutate(() => api.patch(`/api/v1/industries/${id}`, { name }));
  };
  const addCategory = (name: string, parentId: string | null) => {
    setEditing(null);
    if (industryId === null) return;
    run.mutate(() =>
      api.post('/api/v1/categories', { industry_id: industryId, name, parent_id: parentId }),
    );
  };
  const renameCategory = (id: string, name: string) => {
    setEditing(null);
    run.mutate(() => api.patch(`/api/v1/categories/${id}`, { name }));
  };

  return (
    <div className="grid h-full grid-cols-[20rem_1fr] gap-4 p-4">
      <section className="flex min-h-0 flex-col rounded-lg bg-white shadow-sm">
        <h2 className="border-b border-slate-200 px-4 py-3 font-semibold">{t.industries}</h2>
        <ul className="min-h-0 flex-1 overflow-auto p-2">
          {industries.length === 0 && !industriesQ.isPending && (
            <li className="px-2 py-3 text-slate-500">{t.noIndustries}</li>
          )}
          {industries.map((ind) => (
            <li
              key={ind.id}
              className={`flex items-center gap-1 rounded px-2 py-1 ${
                ind.id === industryId ? 'bg-blue-50' : 'hover:bg-slate-50'
              }`}
            >
              {editingIndustry === ind.id ? (
                <NameInput
                  initial={ind.name}
                  onSubmit={(n) => renameIndustry(ind.id, n)}
                  onCancel={() => setEditingIndustry(null)}
                />
              ) : (
                <>
                  <button
                    type="button"
                    onClick={() => setSelected(ind.id)}
                    className={`flex-1 py-1 text-left ${ind.id === industryId ? 'font-medium text-blue-700' : ''}`}
                  >
                    {ind.name}
                  </button>
                  {canEdit && (
                    <>
                      <IconButton
                        label={vi.catalog.common.edit}
                        onClick={() => setEditingIndustry(ind.id)}
                      >
                        <Pencil size={14} />
                      </IconButton>
                      <IconButton
                        danger
                        label={vi.catalog.common.delete}
                        onClick={() =>
                          setConfirm({
                            title: t.deleteIndustry(ind.name),
                            run: () => {
                              run.mutate(async () => {
                                await api.del(`/api/v1/industries/${ind.id}`);
                                if (selected === ind.id) setSelected(null);
                              });
                            },
                          })
                        }
                      >
                        <Trash2 size={14} />
                      </IconButton>
                    </>
                  )}
                </>
              )}
            </li>
          ))}
        </ul>
        {canEdit && (
          <div className="border-t border-slate-200 p-2">
            {addingIndustry ? (
              <NameInput onSubmit={addIndustry} onCancel={() => setAddingIndustry(false)} />
            ) : (
              <button
                type="button"
                onClick={() => setAddingIndustry(true)}
                className={`${btnSecondary} flex w-full items-center justify-center gap-1`}
              >
                <Plus size={14} />
                {t.addIndustry}
              </button>
            )}
          </div>
        )}
      </section>

      <section className="flex min-h-0 flex-col rounded-lg bg-white shadow-sm">
        <h2 className="border-b border-slate-200 px-4 py-3 font-semibold">{t.categories}</h2>
        {industryId === null ? (
          <p className="p-4 text-slate-500">{t.pickIndustry}</p>
        ) : (
          <>
            <ul className="min-h-0 flex-1 overflow-auto p-2">
              {nodes.length === 0 && editing?.kind !== 'child' && (
                <li className="px-2 py-3 text-slate-500">{t.noCategories}</li>
              )}
              {nodes.map(({ category: c, depth }) => (
                <li key={c.id}>
                  <div
                    className="flex items-center gap-1 rounded px-2 py-1 hover:bg-slate-50"
                    style={{ paddingLeft: `${0.5 + depth * 1.5}rem` }}
                  >
                    {editing?.kind === 'rename' && editing.id === c.id ? (
                      <NameInput
                        initial={c.name}
                        onSubmit={(n) => renameCategory(c.id, n)}
                        onCancel={() => setEditing(null)}
                      />
                    ) : (
                      <>
                        <span className="flex-1 py-1">{c.name}</span>
                        {canEdit && (
                          <>
                            <IconButton
                              label={`${t.addChild}: ${c.name}`}
                              onClick={() => setEditing({ kind: 'child', parentId: c.id })}
                            >
                              <Plus size={14} />
                            </IconButton>
                            <IconButton
                              label={`${vi.catalog.common.edit}: ${c.name}`}
                              onClick={() => setEditing({ kind: 'rename', id: c.id })}
                            >
                              <Pencil size={14} />
                            </IconButton>
                            <IconButton
                              danger
                              label={`${vi.catalog.common.delete}: ${c.name}`}
                              onClick={() =>
                                setConfirm({
                                  title: t.deleteCategory(c.name),
                                  run: () =>
                                    run.mutate(() => api.del(`/api/v1/categories/${c.id}`)),
                                })
                              }
                            >
                              <Trash2 size={14} />
                            </IconButton>
                          </>
                        )}
                      </>
                    )}
                  </div>
                  {editing?.kind === 'child' && editing.parentId === c.id && (
                    <div className="flex py-1" style={{ paddingLeft: `${2 + depth * 1.5}rem` }}>
                      <NameInput
                        onSubmit={(n) => addCategory(n, c.id)}
                        onCancel={() => setEditing(null)}
                      />
                    </div>
                  )}
                </li>
              ))}
              {editing?.kind === 'child' && editing.parentId === null && (
                <li className="flex px-2 py-1">
                  <NameInput
                    onSubmit={(n) => addCategory(n, null)}
                    onCancel={() => setEditing(null)}
                  />
                </li>
              )}
            </ul>
            {canEdit && (
              <div className="border-t border-slate-200 p-2">
                <button
                  type="button"
                  onClick={() => setEditing({ kind: 'child', parentId: null })}
                  className={`${btnSecondary} inline-flex items-center gap-1`}
                >
                  <Plus size={14} />
                  {t.addCategory}
                </button>
              </div>
            )}
          </>
        )}
      </section>

      <ConfirmDialog
        open={confirm !== null}
        title={confirm?.title ?? ''}
        danger
        confirmLabel={vi.catalog.common.delete}
        onConfirm={() => {
          confirm?.run();
          setConfirm(null);
        }}
        onCancel={() => setConfirm(null)}
      />
    </div>
  );
}

export function GroupsPage() {
  return (
    <RequirePermission perm="product.view">
      <GroupsContent />
    </RequirePermission>
  );
}
