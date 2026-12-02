import { useInfiniteQuery, useQueryClient } from '@tanstack/react-query';
import { HandCoins, Pencil, Plus, Search, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { Drawer } from '@/components/Drawer';
import { Field } from '@/components/Field';
import { Modal } from '@/components/Modal';
import { MoneyInput } from '@/components/NumberInputs';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import type { PayMethod } from '@/features/purchasing/purchaseModel';
import { docLink } from '@/features/stock/stockModel';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, definitelyNotSaved, errorMessage, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { formatDateTime, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { uuid7 } from '@/lib/uuid7';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import type { Supplier, SupplierPage } from './productModel';

type CashEntry = components['schemas']['CashEntryDto'];
type DebtPage = components['schemas']['DebtPage'];
type SupplierPayment = components['schemas']['SupplierPaymentRequest'];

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

/**
 * Trả nợ NCC (`partner.debt`). Idempotent như thu nợ khách: `id` sinh lúc mở hộp; lỗi mạng / 5xx
 * thì khoá các ô, "Thử lại" gửi lại đúng phiếu đã gửi (máy chính không trừ nợ hai lần).
 */
function PayDialog({ supplier, onClose }: { supplier: Supplier; onClose: () => void }) {
  const api = useApi();
  const qc = useQueryClient();
  const [amount, setAmount] = useState(0);
  const [method, setMethod] = useState<PayMethod>('cash');
  const [note, setNote] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [clientId] = useState(uuid7);
  /** Phiếu đã gửi mà chưa rõ kết quả: khoá ô, "Thử lại" gửi lại đúng phiếu này. */
  const [pending, setPending] = useState<SupplierPayment | null>(null);
  const locked = pending !== null;
  const writeLocked = useWriteLock();

  async function send(body: SupplierPayment) {
    setSaving(true);
    setError(null);
    try {
      const entry = await api.post<CashEntry>(`/api/v1/suppliers/${supplier.id}/payments`, body);
      void qc.invalidateQueries({ queryKey: ['suppliers'] });
      void qc.invalidateQueries({ queryKey: ['supplier-debt', supplier.id] });
      toast.success(entry.replayed ? t.payReplayed(entry.code) : t.paid(entry.code));
      onClose();
    } catch (e) {
      if (definitelyNotSaved(e, pending !== null)) {
        setPending(null);
        setError(reasonMessage(e));
      } else {
        setPending(body);
        // 401/403 lúc "Thử lại": báo lý do (đăng nhập lại / đổi người) nhưng vẫn giữ khoá.
        const why = e instanceof ApiError && e.status >= 400 ? `${reasonMessage(e)} ` : '';
        setError(why + t.payUnknown);
      }
      setSaving(false);
    }
  }

  function pay() {
    if (pending) return void send(pending);
    if (amount <= 0) {
      setError(t.amountError);
      return;
    }
    void send({ id: clientId, amount, method, note: note.trim() || null });
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={t.payTitle(supplier.name)}
      footer={
        <>
          <button type="button" onClick={onClose} className={btnSecondary}>
            {vi.common.cancel}
          </button>
          <button
            type="button"
            onClick={pay}
            disabled={saving || writeLocked}
            className={btnPrimary}
          >
            {locked ? vi.common.retry : t.pay}
          </button>
        </>
      }
    >
      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          pay();
        }}
      >
        {supplier.debt_balance != null && (
          <p>
            {`${t.currentDebt}: `}
            <span className="font-semibold">{formatVnd(supplier.debt_balance)}</span>
          </p>
        )}
        <div className="grid grid-cols-2 gap-3">
          <Field label={t.amount}>
            <MoneyInput
              value={amount}
              invalid={error === t.amountError}
              onChange={setAmount}
              disabled={locked}
            />
          </Field>
          <Field label={t.method}>
            <select
              value={method}
              onChange={(e) => setMethod(e.target.value as PayMethod)}
              disabled={locked}
              className={inputCls}
            >
              {(['cash', 'transfer'] as const).map((m) => (
                <option key={m} value={m}>
                  {vi.purchasing.payMethod[m]}
                </option>
              ))}
            </select>
          </Field>
        </div>
        <Field label={t.note}>
          <input
            value={note}
            maxLength={500}
            onChange={(e) => setNote(e.target.value)}
            disabled={locked}
            className={inputCls}
          />
        </Field>
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}

function DebtHistory({ supplierId }: { supplierId: string }) {
  const api = useApi();
  const list = useInfiniteQuery({
    queryKey: ['supplier-debt', supplierId],
    queryFn: ({ pageParam }) =>
      api.get<DebtPage>(`/api/v1/suppliers/${supplierId}/debt`, {
        cursor: pageParam,
        limit: PAGE_SIZE,
      }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (p) => p.next_cursor ?? undefined,
  });
  const rows = list.data?.pages.flatMap((p) => p.items) ?? [];
  const th = 'px-2 py-2 text-left font-medium text-slate-600';
  return (
    <div>
      <table className="w-full border-collapse">
        <thead className="bg-slate-50">
          <tr className="border-b border-slate-200">
            <th className={`${th} w-36`}>{t.time}</th>
            <th className={th}>{t.kind}</th>
            <th className={`${th} w-28`}>{t.doc}</th>
            <th className={`${th} w-28 text-right`}>{t.delta}</th>
            <th className={`${th} w-28 text-right`}>{t.balanceAfter}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((d) => {
            const to = docLink(d.ref_type, d.ref_id);
            return (
              <tr key={d.id} className="border-b border-slate-100">
                <td className="px-2 py-1.5">{formatDateTime(d.created_at)}</td>
                <td className="px-2 py-1.5">
                  <div>{vi.debtKind[d.kind] ?? d.kind}</div>
                  {d.note && <div className="text-xs text-slate-500">{d.note}</div>}
                </td>
                <td className="px-2 py-1.5 font-mono text-xs">
                  {d.ref_code &&
                    (to ? (
                      <Link to={to} className="text-blue-700 hover:underline">
                        {d.ref_code}
                      </Link>
                    ) : (
                      d.ref_code
                    ))}
                </td>
                <td
                  className={`px-2 py-1.5 text-right ${d.delta < 0 ? 'text-emerald-700' : 'text-red-600'}`}
                >
                  {`${d.delta > 0 ? '+' : ''}${formatVnd(d.delta)}`}
                </td>
                <td className="px-2 py-1.5 text-right font-medium">{formatVnd(d.balance_after)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {list.isPending && <p className="p-3 text-slate-500">{vi.catalog.common.loading}</p>}
      {list.isError && <p className="p-3 text-red-600">{errorMessage(list.error)}</p>}
      {!list.isPending && !list.isError && rows.length === 0 && (
        <p className="p-3 text-slate-500">{t.historyEmpty}</p>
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
  );
}

function SupplierDrawer({
  supplier,
  onClose,
  onPay,
}: {
  supplier: Supplier;
  onClose: () => void;
  onPay?: () => void;
}) {
  const canViewCost = useSession((st) => st.can('product.view_cost'));
  return (
    <Drawer open onClose={onClose} title={t.details(supplier.name)}>
      <dl className="mb-4 grid grid-cols-[8rem_1fr] gap-x-3 gap-y-1">
        <dt className="text-slate-500">{t.code}</dt>
        <dd className="font-mono text-xs leading-5">{supplier.code}</dd>
        <dt className="text-slate-500">{t.phone}</dt>
        <dd>{supplier.phone || '—'}</dd>
        <dt className="text-slate-500">{t.address}</dt>
        <dd>{supplier.address || '—'}</dd>
        {supplier.debt_balance != null && (
          <>
            <dt className="text-slate-500">{t.debt}</dt>
            <dd className="font-semibold">{formatVnd(supplier.debt_balance)}</dd>
          </>
        )}
      </dl>
      <div className="mb-2 flex items-center justify-between">
        <h3 className="font-semibold">{t.debtHistory}</h3>
        {onPay && (
          <button
            type="button"
            onClick={onPay}
            className={`${btnPrimary} inline-flex items-center gap-1`}
          >
            <HandCoins size={14} />
            {t.pay}
          </button>
        )}
      </div>
      {canViewCost ? (
        <DebtHistory supplierId={supplier.id} />
      ) : (
        <p className="text-slate-500">{t.historyNeedsCost}</p>
      )}
    </Drawer>
  );
}

function SuppliersContent() {
  const api = useApi();
  const qc = useQueryClient();
  const canEdit = useSession((st) => st.can('partner.edit'));
  const canViewCost = useSession((st) => st.can('product.view_cost'));
  const canDebt = useSession((st) => st.can('partner.debt'));
  // `?q=` (link từ báo cáo công nợ) điền sẵn ô tìm.
  const [params] = useSearchParams();
  const [search, setSearch] = useState(() => params.get('q') ?? '');
  const q = useDebouncedValue(search.trim(), 250);
  const [dialog, setDialog] = useState<{ supplier: Supplier | null } | null>(null);
  const [toDelete, setToDelete] = useState<Supplier | null>(null);
  const [detailId, setDetailId] = useState<string | null>(null);
  const [payId, setPayId] = useState<string | null>(null);

  const list = useInfiniteQuery({
    queryKey: ['suppliers', q],
    queryFn: ({ pageParam }) =>
      api.get<SupplierPage>('/api/v1/suppliers', { q, cursor: pageParam, limit: PAGE_SIZE }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (p) => p.next_cursor ?? undefined,
  });
  const rows = list.data?.pages.flatMap((p) => p.items) ?? [];
  // Lấy từ danh sách mới nhất để công nợ cập nhật ngay sau khi trả nợ.
  const detail = rows.find((r) => r.id === detailId);
  const paying = rows.find((r) => r.id === payId);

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
              {canViewCost && <th className={`${th} w-32 text-right`}>{t.debt}</th>}
              <th className="w-28" />
            </tr>
          </thead>
          <tbody>
            {rows.map((s) => (
              <tr
                key={s.id}
                tabIndex={0}
                onClick={() => setDetailId(s.id)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && e.target === e.currentTarget) setDetailId(s.id);
                }}
                className="cursor-pointer border-b border-slate-100 hover:bg-slate-50 focus:bg-blue-50 focus:outline-none"
              >
                <td className="px-3 py-2 font-mono text-xs">{s.code}</td>
                <td className="px-3 py-2">{s.name}</td>
                <td className="px-3 py-2">{s.phone}</td>
                <td className="px-3 py-2">{s.address}</td>
                <td className="px-3 py-2">{s.tax_code}</td>
                {canViewCost && (
                  <td className="px-3 py-2 text-right">
                    {s.debt_balance == null ? '—' : formatVnd(s.debt_balance)}
                  </td>
                )}
                <td className="px-3 py-1 text-right" onClick={(e) => e.stopPropagation()}>
                  {canDebt && (
                    <button
                      type="button"
                      aria-label={`${t.pay}: ${s.name}`}
                      title={t.pay}
                      onClick={() => setPayId(s.id)}
                      className="rounded p-1.5 text-emerald-700 hover:bg-emerald-50"
                    >
                      <HandCoins size={14} />
                    </button>
                  )}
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
      {detail && (
        <SupplierDrawer
          supplier={detail}
          onClose={() => setDetailId(null)}
          onPay={canDebt ? () => setPayId(detail.id) : undefined}
        />
      )}
      {paying && <PayDialog supplier={paying} onClose={() => setPayId(null)} />}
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
