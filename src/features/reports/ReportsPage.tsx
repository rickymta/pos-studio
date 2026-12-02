// Báo cáo (`/reports?tab=&from=&to=&group=&…`, spec 7.8): tham số nằm trên URL để link và quay
// lại được. Tab hiện theo quyền (T6): Doanh thu / Hàng bán chạy `report.sales`, Lợi nhuận thêm
// `report.profit`, Xuất nhập tồn `product.view`, Công nợ `partner.view`, Ca
// `cash.view_all_shifts`. Sự kiện chỉ đánh dấu số liệu cũ, không tự chạy lại (T13).
import { Tabs } from 'radix-ui';
import { useSearchParams } from 'react-router';
import { DateRangeBar } from '@/components/DateRangeBar';
import { fitGroup, MAX_DAY_GROUP_DAYS, rangeDays, ymd } from '@/components/dateRange';
import type { DateRangeValue, ReportGroup } from '@/components/dateRange';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { DebtsTab } from './DebtsTab';
import { MovementTab } from './MovementTab';
import { ProductsTab } from './ProductsTab';
import { ProfitTab } from './ProfitTab';
import { REPORT_TABS } from './reportModel';
import type { ReportTab } from './reportModel';
import type { ReportCtx } from './reportQuery';
import { SalesTab } from './SalesTab';
import { ShiftsTab } from './ShiftsTab';

const t = vi.reports;

/** Tab dùng nhóm theo kỳ (các tab khác chỉ có khoảng ngày). */
const GROUPED: readonly ReportTab[] = ['sales', 'profit'];

/** Tham số riêng của từng tab: bỏ khi đổi tab để URL gọn và không mang bộ lọc lạ sang. */
const TAB_PARAMS: Record<ReportTab, string[]> = {
  sales: ['shift_id', 'cashier_id', 'device_id', 'category_id'],
  profit: ['shift_id', 'cashier_id', 'device_id', 'category_id'],
  products: ['shift_id', 'cashier_id', 'device_id', 'category_id', 'by', 'sort', 'q'],
  movement: ['q', 'category_id', 'only_active'],
  debts: ['party', 'q', 'only_nonzero'],
  shifts: ['device_id'],
};

/** Tham số trùng tên nhưng nghĩa khác nhau giữa các tab (ô tìm: sản phẩm / danh mục / đối tác):
 * luôn bỏ khi đổi tab, kể cả khi tab mới cũng dùng. */
const TAB_LOCAL: readonly string[] = ['q'];

function isYmd(s: string | null): s is string {
  return s !== null && /^\d{4}-\d{2}-\d{2}$/.test(s);
}

export function ReportsPage() {
  const [params, setParams] = useSearchParams();
  const perms = useSession((s) => s.permissions);
  const tabs = REPORT_TABS.filter((tab) => tab.perms.every((p) => perms.includes(p)));

  if (tabs.length === 0) {
    return <div className="p-6 text-slate-500">{t.noTabs}</div>;
  }

  const requested = params.get('tab');
  const tab = tabs.find((x) => x.key === requested)?.key ?? tabs[0]!.key;
  const today = ymd(new Date());
  const from = isYmd(params.get('from')) ? params.get('from')! : today;
  const to = isYmd(params.get('to')) ? params.get('to')! : today;
  const rawGroup = params.get('group');
  const group0: ReportGroup = rawGroup === 'week' || rawGroup === 'month' ? rawGroup : 'day';
  // Nhóm ngày quá 186 ngày máy chính từ chối: đổi sang tuần ngay ở đây (URL tay / link cũ).
  const group = rangeDays(from, to) > MAX_DAY_GROUP_DAYS ? fitGroup(group0, 999) : group0;

  function update(patch: Record<string, string | null>, push = false) {
    setParams(
      (prev) => {
        const next = new URLSearchParams(prev);
        for (const [k, v] of Object.entries(patch)) {
          if (v === null || v === '') next.delete(k);
          else next.set(k, v);
        }
        return next;
      },
      { replace: !push },
    );
  }

  const ctx: ReportCtx = {
    from,
    to,
    group,
    param: (k) => params.get(k) ?? '',
    set: (patch) => update(patch),
  };

  function changeTab(next: string) {
    const patch: Record<string, string | null> = { tab: next };
    for (const k of TAB_PARAMS[tab])
      if (TAB_LOCAL.includes(k) || !TAB_PARAMS[next as ReportTab]?.includes(k)) patch[k] = null;
    update(patch, true);
  }

  function changeRange(v: DateRangeValue) {
    const patch: Record<string, string | null> = { from: v.from, to: v.to };
    if (v.group) patch.group = v.group === 'day' ? null : v.group;
    update(patch);
  }

  const tabCls =
    'border-b-2 px-4 py-2 whitespace-nowrap data-[state=active]:border-blue-600 data-[state=active]:font-medium data-[state=active]:text-blue-700 data-[state=inactive]:border-transparent';

  return (
    <div className="flex flex-col gap-3 p-4">
      <h1 className="text-lg font-semibold">{t.title}</h1>
      <Tabs.Root value={tab} onValueChange={changeTab} className="flex flex-col gap-3">
        <Tabs.List className="flex overflow-x-auto border-b border-slate-200">
          {tabs.map((x) => (
            <Tabs.Trigger key={x.key} value={x.key} className={tabCls}>
              {t.tabs[x.key]}
            </Tabs.Trigger>
          ))}
        </Tabs.List>
        <DateRangeBar
          value={GROUPED.includes(tab) ? { from, to, group } : { from, to }}
          onChange={changeRange}
        />
        {tabs.map((x) => (
          <Tabs.Content key={x.key} value={x.key}>
            {x.key === tab && <TabBody tab={x.key} ctx={ctx} />}
          </Tabs.Content>
        ))}
      </Tabs.Root>
    </div>
  );
}

function TabBody({ tab, ctx }: { tab: ReportTab; ctx: ReportCtx }) {
  switch (tab) {
    case 'sales':
      return <SalesTab ctx={ctx} />;
    case 'profit':
      return <ProfitTab ctx={ctx} />;
    case 'products':
      return <ProductsTab ctx={ctx} />;
    case 'movement':
      return <MovementTab ctx={ctx} />;
    case 'debts':
      return <DebtsTab ctx={ctx} />;
    case 'shifts':
      return <ShiftsTab ctx={ctx} />;
  }
}
