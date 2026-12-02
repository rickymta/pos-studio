// Phần dùng chung (giao diện) của các tab Báo cáo: dải "Có số liệu mới", thẻ số, khối, bộ lọc
// bán hàng (ca / thu ngân / quầy / danh mục), ô tìm.
import { useQuery } from '@tanstack/react-query';
import type { UseQueryResult } from '@tanstack/react-query';
import { RefreshCw, Search } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { inlineInputCls, inputCls } from '@/components/styles';
import type { Shift, ShiftPage } from '@/features/cash/cashModel';
import { flattenCategories } from '@/features/catalog/categoryTree';
import type { Category, Industry } from '@/features/catalog/productModel';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { formatDateTime } from '@/lib/format';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import type { SalesReport } from './reportModel';
import { useReport } from './reportQuery';
import type { ReportCtx } from './reportQuery';

const t = vi.reports;

/** "Có số liệu mới — Làm mới": dữ liệu đang xem đã bị sự kiện đánh dấu cũ. */
export function StaleBanner({
  stale,
  fetching,
  onRefresh,
}: {
  stale: boolean;
  fetching: boolean;
  onRefresh: () => void;
}) {
  if (!stale && !fetching) return null;
  return (
    <div
      role="status"
      className="flex items-center gap-3 rounded border border-amber-200 bg-amber-50 px-3 py-2 text-amber-800"
    >
      {fetching ? (
        <span>{t.loading}</span>
      ) : (
        <>
          <span>{t.stale}</span>
          <button
            type="button"
            onClick={onRefresh}
            className="inline-flex items-center gap-1 font-medium text-blue-700 hover:underline"
          >
            <RefreshCw size={14} />
            {t.refresh}
          </button>
        </>
      )}
    </div>
  );
}

/** Phần chung của `useQuery` / `useInfiniteQuery` mà dải trạng thái cần. */
type QueryLike = Pick<
  UseQueryResult<unknown>,
  'isPending' | 'isSuccess' | 'isError' | 'isStale' | 'isPlaceholderData' | 'isFetching' | 'error'
> & { data: unknown; refetch: () => Promise<unknown> };

/** Dải trạng thái của một truy vấn báo cáo (đang tải lại / bị đánh dấu cũ). */
export function QueryStatus({ q }: { q: QueryLike }) {
  if (q.isPending) return null;
  return (
    <StaleBanner
      stale={q.isSuccess && q.isStale && !q.isPlaceholderData}
      fetching={q.isFetching}
      onRefresh={() => void q.refetch()}
    />
  );
}

/** Đang tải lần đầu / lỗi; `null` khi đã có dữ liệu. */
export function QueryFallback({ q }: { q: QueryLike }) {
  if (q.isPending) return <p className="text-slate-500">{t.loading}</p>;
  if (q.isError && q.data === undefined)
    return (
      <p role="alert" className="text-red-600">
        {t.loadFailed}: {errorMessage(q.error)}
      </p>
    );
  return null;
}

export function Stat({
  label,
  value,
  sub,
  cls = '',
}: {
  label: string;
  value: string;
  sub?: string;
  cls?: string;
}) {
  return (
    <div
      role="group"
      aria-label={label}
      className="min-w-0 rounded border border-slate-200 bg-white px-3 py-2"
    >
      <div className="text-slate-500">{label}</div>
      <div className={`text-lg font-semibold ${cls}`}>{value}</div>
      {sub && <div className="text-xs text-slate-500">{sub}</div>}
    </div>
  );
}

export function Section({
  title,
  action,
  children,
}: {
  title: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section
      aria-label={title}
      className="flex min-w-0 flex-col gap-2 rounded border border-slate-200 bg-white p-3"
    >
      <div className="flex items-center justify-between gap-2">
        <h2 className="font-medium text-slate-700">{title}</h2>
        {action}
      </div>
      {children}
    </section>
  );
}
/** Lọc danh mục (gồm danh mục con), cần `product.view` để đọc danh mục. */
export function CategorySelect({
  value,
  onChange,
}: {
  value: string;
  onChange: (v: string) => void;
}) {
  const api = useApi();
  const can = useSession((s) => s.can('product.view'));
  const industries = useQuery({
    queryKey: ['industries'],
    queryFn: () => api.get<Industry[]>('/api/v1/industries'),
    enabled: can,
  });
  const categories = useQuery({
    queryKey: ['categories'],
    queryFn: () => api.get<Category[]>('/api/v1/categories'),
    enabled: can,
  });
  if (!can) return null;
  return (
    <select
      aria-label={t.filters.category}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      className={`${inlineInputCls} w-52`}
    >
      <option value="">{`${t.filters.category}: ${t.all}`}</option>
      {(industries.data ?? []).map((ind) => (
        <optgroup key={ind.id} label={ind.name}>
          {flattenCategories((categories.data ?? []).filter((c) => c.industry_id === ind.id)).map(
            ({ category, depth }) => (
              <option key={category.id} value={category.id}>
                {`${'— '.repeat(depth)}${category.name}`}
              </option>
            ),
          )}
        </optgroup>
      ))}
    </select>
  );
}

/** Ô tìm ghi lên URL sau 300 ms ngừng gõ. */
export function SearchBox({
  value,
  onCommit,
  placeholder,
}: {
  value: string;
  onCommit: (v: string) => void;
  placeholder: string;
}) {
  const [text, setText] = useState(value);
  const debounced = useDebouncedValue(text.trim(), 300);
  const commit = useRef(onCommit);
  useEffect(() => {
    commit.current = onCommit;
  });
  useEffect(() => {
    if (debounced !== value) commit.current(debounced);
    // Chỉ khi chữ gõ đổi; `value` đổi từ URL (quay lại trang) thì ô đã khởi tạo theo nó.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [debounced]);
  return (
    <div className="relative w-72">
      <Search size={14} className="absolute top-2.5 left-2.5 text-slate-400" />
      <input
        type="search"
        aria-label={t.filters.search}
        placeholder={placeholder}
        value={text}
        onChange={(e) => setText(e.target.value)}
        className={`${inputCls} pl-8`}
      />
    </div>
  );
}

/**
 * Bộ lọc ca / thu ngân / quầy / danh mục. Danh sách thu ngân và quầy lấy từ chính báo cáo doanh
 * thu của khoảng (không cần quyền người dùng / thiết bị); ca lấy từ danh sách ca (`cash.shift`).
 */
export function SalesFilterBar({ ctx }: { ctx: ReportCtx }) {
  const api = useApi();
  const canShift = useSession((s) => s.can('cash.shift'));
  const range = { from: ctx.from, to: ctx.to, group: ctx.group };
  // Cùng key với tab Doanh thu khi chưa lọc: không gọi thêm.
  const base = useReport<SalesReport>('sales', 'sales', range);
  const shifts = useQuery({
    queryKey: ['shifts', { from: ctx.from, to: ctx.to, limit: 100 }],
    queryFn: () => api.get<ShiftPage>('/api/v1/shifts', { from: ctx.from, to: ctx.to, limit: 100 }),
    enabled: canShift,
  });
  const shiftId = ctx.param('shift_id');
  const cashierId = ctx.param('cashier_id');
  const deviceId = ctx.param('device_id');
  const categoryId = ctx.param('category_id');
  const people = base.data?.by_cashier.filter((r) => r.id) ?? [];
  const devices = base.data?.by_device.filter((r) => r.id) ?? [];
  const shiftList: Shift[] = shifts.data?.items ?? [];
  const any = shiftId || cashierId || deviceId || categoryId;
  return (
    <div className="flex flex-wrap items-center gap-2">
      {(canShift || shiftId) && (
        <select
          aria-label={t.filters.shift}
          value={shiftId}
          onChange={(e) => ctx.set({ shift_id: e.target.value })}
          className={`${inlineInputCls} w-60`}
        >
          <option value="">{`${t.filters.shift}: ${t.all}`}</option>
          {shiftId && !shiftList.some((s) => s.id === shiftId) && (
            <option value={shiftId}>{shiftId}</option>
          )}
          {shiftList.map((s) => (
            <option key={s.id} value={s.id}>
              {t.filters.shiftOption(s.device_name, formatDateTime(s.opened_at))}
            </option>
          ))}
        </select>
      )}
      <select
        aria-label={t.filters.cashier}
        value={cashierId}
        onChange={(e) => ctx.set({ cashier_id: e.target.value })}
        className={`${inlineInputCls} w-48`}
      >
        <option value="">{`${t.filters.cashier}: ${t.all}`}</option>
        {cashierId && !people.some((p) => p.id === cashierId) && (
          <option value={cashierId}>{cashierId}</option>
        )}
        {people.map((p) => (
          <option key={p.id!} value={p.id!}>
            {p.name}
          </option>
        ))}
      </select>
      <select
        aria-label={t.filters.device}
        value={deviceId}
        onChange={(e) => ctx.set({ device_id: e.target.value })}
        className={`${inlineInputCls} w-44`}
      >
        <option value="">{`${t.filters.device}: ${t.all}`}</option>
        {deviceId && !devices.some((d) => d.id === deviceId) && (
          <option value={deviceId}>{deviceId}</option>
        )}
        {devices.map((d) => (
          <option key={d.id!} value={d.id!}>
            {d.name}
          </option>
        ))}
      </select>
      <CategorySelect value={categoryId} onChange={(v) => ctx.set({ category_id: v })} />
      {any && (
        <button
          type="button"
          className="text-blue-700 hover:underline"
          onClick={() =>
            ctx.set({ shift_id: null, cashier_id: null, device_id: null, category_id: null })
          }
        >
          {t.filters.clear}
        </button>
      )}
    </div>
  );
}
