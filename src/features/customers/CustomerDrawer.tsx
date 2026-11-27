import { useInfiniteQuery, useQuery, useQueryClient } from '@tanstack/react-query';
import { HandCoins } from 'lucide-react';
import { Tabs } from 'radix-ui';
import { useState } from 'react';
import { Link } from 'react-router';
import { Drawer } from '@/components/Drawer';
import { Field } from '@/components/Field';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { SaleStatusBadge } from '@/features/sales/InvoiceListPage';
import type { InvoicePage } from '@/features/sales/returnModel';
import { docLink } from '@/features/stock/stockModel';
import { ApiError, errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import type { components } from '@/lib/api/schema';
import { formatDateTime, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

export type Customer = components['schemas']['CustomerDto'];
type DebtPage = components['schemas']['DebtPage'];

const t = vi.customers;
const PAGE_SIZE = 50;
const tabCls =
  'border-b-2 px-4 py-2 data-[state=active]:border-blue-600 data-[state=active]:font-medium data-[state=active]:text-blue-700 data-[state=inactive]:border-transparent';

interface Draft {
  code: string;
  name: string;
  phone: string;
  address: string;
  note: string;
}

function CustomerForm({
  customer,
  initial,
  readOnly,
  onSaved,
  onCancel,
}: {
  customer: Customer | null;
  initial?: Partial<Draft>;
  readOnly: boolean;
  onSaved: (c: Customer) => void;
  onCancel: () => void;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const [draft, setDraft] = useState<Draft>(() => ({
    code: customer?.code ?? '',
    name: customer?.name ?? initial?.name ?? '',
    phone: customer?.phone ?? initial?.phone ?? '',
    address: customer?.address ?? '',
    note: customer?.note ?? '',
  }));
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const set = (k: keyof Draft, v: string) => setDraft((d) => ({ ...d, [k]: v }));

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
    };
    try {
      const c = customer
        ? await api.patch<Customer>(`/api/v1/customers/${customer.id}`, common)
        : await api.post<Customer>('/api/v1/customers', {
            ...common,
            code: draft.code.trim() || null,
          });
      qc.setQueryData(['customer', c.id], c);
      invalidateSales(qc);
      toast.success(customer ? vi.catalog.common.saved : t.created(c.code));
      setSaving(false);
      onSaved(c);
    } catch (e) {
      const d =
        e instanceof ApiError
          ? (e.details as { field?: string; reason?: string } | undefined)
          : undefined;
      if (e instanceof ApiError && e.code === 'VALIDATION_FAILED' && d?.field) {
        setErrors({ [d.field]: d.reason ?? e.message });
      } else toast.error(errorMessage(e));
      setSaving(false);
    }
  }

  const f = (k: keyof Draft) => `${inputCls} ${errors[k] ? inputErrCls : ''}`;
  return (
    <form
      className="grid grid-cols-2 gap-x-4 gap-y-3"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
      onKeyDown={(e) => {
        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
          e.preventDefault();
          void save();
        }
      }}
    >
      <Field label={t.code} error={errors.code} hint={customer ? undefined : t.codeHint}>
        <input
          value={draft.code}
          disabled={customer !== null || readOnly}
          onChange={(e) => set('code', e.target.value)}
          className={f('code')}
        />
      </Field>
      <Field label={t.name} error={errors.name}>
        <input
          autoFocus={!readOnly}
          value={draft.name}
          disabled={readOnly}
          onChange={(e) => set('name', e.target.value)}
          className={f('name')}
        />
      </Field>
      <Field label={t.phone} error={errors.phone}>
        <input
          inputMode="tel"
          value={draft.phone}
          disabled={readOnly}
          onChange={(e) => set('phone', e.target.value)}
          className={f('phone')}
        />
      </Field>
      <Field label={t.address} error={errors.address}>
        <input
          value={draft.address}
          disabled={readOnly}
          onChange={(e) => set('address', e.target.value)}
          className={f('address')}
        />
      </Field>
      <Field label={t.note} error={errors.note} className="col-span-2">
        <textarea
          rows={2}
          value={draft.note}
          disabled={readOnly}
          onChange={(e) => set('note', e.target.value)}
          className={f('note')}
        />
      </Field>
      {!readOnly && (
        <div className="col-span-2 flex justify-end gap-2">
          <button type="button" onClick={onCancel} className={btnSecondary}>
            {vi.common.cancel}
          </button>
          <button type="submit" disabled={saving} className={btnPrimary}>
            {vi.common.save}
          </button>
        </div>
      )}
    </form>
  );
}

function PurchaseHistory({ customerId }: { customerId: string }) {
  const api = useApi();
  const list = useInfiniteQuery({
    queryKey: ['invoices', { customer_id: customerId }],
    queryFn: ({ pageParam }) =>
      api.get<InvoicePage>('/api/v1/invoices', {
        customer_id: customerId,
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
            <th className={`${th} w-28`}>{vi.sales.invoiceList.code}</th>
            <th className={`${th} w-36`}>{t.time}</th>
            <th className={th}>{vi.sales.invoiceList.status}</th>
            <th className={`${th} w-28 text-right`}>{vi.sales.invoiceList.total}</th>
            <th className={`${th} w-28 text-right`}>{vi.sales.invoiceList.debt}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.id} className="border-b border-slate-100">
              <td className="px-2 py-1.5 font-mono text-xs">
                <Link to={`/invoices/${r.id}`} className="text-blue-700 hover:underline">
                  {r.code}
                </Link>
              </td>
              <td className="px-2 py-1.5">{formatDateTime(r.created_at)}</td>
              <td className="px-2 py-1.5">
                <SaleStatusBadge status={r.status} />
              </td>
              <td className="px-2 py-1.5 text-right">{formatVnd(r.total)}</td>
              <td className="px-2 py-1.5 text-right text-amber-700">
                {r.debt_amount > 0 ? formatVnd(r.debt_amount) : ''}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {list.isPending && <p className="p-3 text-slate-500">{vi.catalog.common.loading}</p>}
      {list.isError && <p className="p-3 text-red-600">{errorMessage(list.error)}</p>}
      {!list.isPending && !list.isError && rows.length === 0 && (
        <p className="p-3 text-slate-500">{t.purchasesEmpty}</p>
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

function DebtHistory({ customerId }: { customerId: string }) {
  const api = useApi();
  const list = useInfiniteQuery({
    queryKey: ['customer-debt', customerId],
    queryFn: ({ pageParam }) =>
      api.get<DebtPage>(`/api/v1/customers/${customerId}/debt`, {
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
                  <div>{vi.customerDebtKind[d.kind] ?? d.kind}</div>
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

interface CustomerDrawerProps {
  /** `null`: tạo khách mới (chỉ có form). */
  customerId: string | null;
  /** Giá trị gợi ý khi tạo mới (vd. số điện thoại vừa gõ ở màn bán hàng). */
  initial?: { name?: string; phone?: string };
  initialTab?: 'info' | 'purchases' | 'debt';
  onClose: () => void;
  /** Sau khi lưu; tạo mới thì mặc định đóng ngăn. */
  onSaved?: (c: Customer) => void;
  /** Có thì hiện nút "Thu nợ" (nơi gọi đã kiểm `partner.debt`). */
  onCollect?: (c: Customer) => void;
}

/**
 * Ngăn khách hàng: tạo / sửa (`partner.edit`), thẻ "Lịch sử mua" (cần quyền xem hoá đơn) và thẻ
 * "Công nợ" (`partner.view`).
 */
export function CustomerDrawer({
  customerId,
  initial,
  initialTab = 'info',
  onClose,
  onSaved,
  onCollect,
}: CustomerDrawerProps) {
  const api = useApi();
  const canEdit = useSession((s) => s.can('partner.edit'));
  const canInvoices = useSession((s) => s.can('sale.sell') || s.can('sale.return'));
  const [tab, setTab] = useState(initialTab);
  const detail = useQuery({
    queryKey: ['customer', customerId],
    queryFn: () => api.get<Customer>(`/api/v1/customers/${customerId}`),
    enabled: customerId !== null,
    retry: false,
  });

  if (customerId === null) {
    return (
      <Drawer open onClose={onClose} title={t.newTitle} widthClass="w-[36rem]">
        <CustomerForm
          customer={null}
          initial={initial}
          readOnly={false}
          onSaved={(c) => {
            onSaved?.(c);
            onClose();
          }}
          onCancel={onClose}
        />
      </Drawer>
    );
  }

  const c = detail.data;
  return (
    <Drawer open onClose={onClose} title={c ? t.details(c.name) : t.title}>
      {detail.isPending && <p className="text-slate-500">{vi.catalog.common.loading}</p>}
      {detail.isError && <p className="text-red-600">{errorMessage(detail.error)}</p>}
      {c && (
        <>
          <div className="mb-3 flex items-center gap-3">
            <span className="text-slate-600">{t.debt}:</span>
            <span
              className={`text-base font-semibold ${c.debt_balance > 0 ? 'text-amber-700' : ''}`}
            >
              {formatVnd(c.debt_balance)}
            </span>
            {onCollect && (
              <button
                type="button"
                onClick={() => onCollect(c)}
                className={`${btnPrimary} ml-auto inline-flex items-center gap-1`}
              >
                <HandCoins size={14} />
                {t.collect}
              </button>
            )}
          </div>
          <Tabs.Root value={tab} onValueChange={(v) => setTab(v as typeof tab)}>
            <Tabs.List className="mb-3 flex border-b border-slate-200">
              <Tabs.Trigger value="info" className={tabCls}>
                {t.tabInfo}
              </Tabs.Trigger>
              {canInvoices && (
                <Tabs.Trigger value="purchases" className={tabCls}>
                  {t.tabPurchases}
                </Tabs.Trigger>
              )}
              <Tabs.Trigger value="debt" className={tabCls}>
                {t.tabDebt}
              </Tabs.Trigger>
            </Tabs.List>
            <Tabs.Content value="info">
              <CustomerForm
                key={c.updated_at}
                customer={c}
                readOnly={!canEdit}
                onSaved={(saved) => onSaved?.(saved)}
                onCancel={onClose}
              />
            </Tabs.Content>
            {canInvoices && (
              <Tabs.Content value="purchases">
                <PurchaseHistory customerId={c.id} />
              </Tabs.Content>
            )}
            <Tabs.Content value="debt">
              <DebtHistory customerId={c.id} />
            </Tabs.Content>
          </Tabs.Root>
        </>
      )}
    </Drawer>
  );
}
