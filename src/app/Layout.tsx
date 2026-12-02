import { useQuery } from '@tanstack/react-query';
import {
  Barcode,
  BookOpen,
  ChartColumn,
  ClipboardCheck,
  Clock,
  DatabaseBackup,
  Contact,
  LayoutDashboard,
  FileSpreadsheet,
  LogOut,
  MonitorSmartphone,
  Package,
  PackagePlus,
  ReceiptText,
  RotateCcw,
  Settings,
  ShieldCheck,
  ShoppingCart,
  Tags,
  Truck,
  Undo2,
  Users,
  Warehouse,
} from 'lucide-react';
import { useEffect } from 'react';
import { NavLink, Outlet } from 'react-router';
import { ConnectionBanner } from '@/components/ConnectionBanner';
import { SafetyBanner } from '@/components/SafetyBanner';
import { Toaster } from '@/components/Toaster';
import { REPORT_NAV_PERMS } from '@/features/reports/reportModel';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

type Health = components['schemas']['HealthResponse'];
type Me = components['schemas']['MeResponse'];

/**
 * `perm` là mảng: có một trong các quyền là hiện mục; mảng rỗng: mọi người đăng nhập (Tổng quan
 * tự lọc từng thẻ theo quyền).
 */
const items: { to: string; label: string; icon: typeof Package; perm: string | string[] }[] = [
  { to: '/overview', label: vi.nav.overview, icon: LayoutDashboard, perm: [] },
  { to: '/reports', label: vi.nav.reports, icon: ChartColumn, perm: REPORT_NAV_PERMS },
  { to: '/pos', label: vi.nav.pos, icon: ShoppingCart, perm: 'sale.sell' },
  {
    to: '/invoices',
    label: vi.nav.invoices,
    icon: ReceiptText,
    perm: ['sale.sell', 'sale.return'],
  },
  { to: '/sale-returns', label: vi.nav.saleReturns, icon: RotateCcw, perm: 'sale.return' },
  { to: '/customers', label: vi.nav.customers, icon: Contact, perm: 'partner.view' },
  { to: '/shifts', label: vi.nav.shifts, icon: Clock, perm: 'cash.shift' },
  {
    to: '/cash-book',
    label: vi.nav.cashBook,
    icon: BookOpen,
    perm: ['cash.view_all_shifts', 'cash.entry'],
  },
  { to: '/products', label: vi.nav.products, icon: Package, perm: 'product.view' },
  { to: '/categories', label: vi.nav.categories, icon: Tags, perm: 'product.view' },
  { to: '/suppliers', label: vi.nav.suppliers, icon: Truck, perm: 'partner.view' },
  { to: '/purchases', label: vi.nav.purchases, icon: PackagePlus, perm: 'purchase.create' },
  {
    to: '/purchase-returns',
    label: vi.nav.purchaseReturns,
    icon: Undo2,
    perm: ['purchase.return', 'purchase.complete'],
  },
  { to: '/stocktakes', label: vi.nav.stocktakes, icon: ClipboardCheck, perm: 'stocktake.count' },
  { to: '/stock', label: vi.nav.stock, icon: Warehouse, perm: 'product.view' },
  { to: '/labels', label: vi.nav.labels, icon: Barcode, perm: 'product.view' },
  { to: '/import', label: vi.nav.import, icon: FileSpreadsheet, perm: 'product.import' },
  { to: '/users', label: vi.nav.users, icon: Users, perm: 'system.users' },
  { to: '/roles', label: vi.nav.roles, icon: ShieldCheck, perm: 'system.users' },
  { to: '/devices', label: vi.nav.devices, icon: MonitorSmartphone, perm: 'system.devices' },
  { to: '/settings', label: vi.nav.settings, icon: Settings, perm: 'system.settings' },
  { to: '/backup', label: vi.nav.backup, icon: DatabaseBackup, perm: 'system.backup' },
];

export function Layout() {
  const api = useApi();
  const user = useSession((s) => s.user);
  const visible = useSession((s) =>
    items
      .filter((i) => {
        const perms = typeof i.perm === 'string' ? [i.perm] : i.perm;
        return perms.length === 0 || perms.some((p) => s.can(p));
      })
      .map((i) => i.to)
      .join('|'),
  );
  const sessionToken = useSession((s) => s.sessionToken);
  const health = useQuery({
    queryKey: ['health'],
    queryFn: () => api.get<Health>('/api/v1/health'),
  });
  // Làm mới quyền từ máy chính; phiên hết hạn thì 401 sẽ tự đưa về màn đăng nhập.
  const me = useQuery({
    queryKey: ['me', sessionToken],
    queryFn: () => api.get<Me>('/api/v1/auth/me'),
  });

  useEffect(() => {
    if (me.data) useSession.getState().setMe(me.data);
  }, [me.data]);

  async function logout() {
    try {
      await api.post('/api/v1/auth/logout');
    } catch {
      // Phiên có thể đã hết hạn; vẫn xoá phiên cục bộ.
    }
    useSession.getState().clearSession();
  }

  return (
    <div className="flex h-full">
      <aside className="w-52 shrink-0 border-r border-slate-200 bg-white">
        <div className="px-4 py-3 text-base font-semibold text-blue-700">{vi.app.name}</div>
        <nav className="space-y-0.5 px-2">
          {items
            .filter((i) => visible.split('|').includes(i.to))
            .map(({ to, label, icon: Icon }) => (
              <NavLink
                key={to}
                to={to}
                className={({ isActive }) =>
                  `flex items-center gap-2 rounded px-3 py-2 ${
                    isActive ? 'bg-blue-50 font-medium text-blue-700' : 'hover:bg-slate-100'
                  }`
                }
              >
                <Icon size={16} />
                {label}
              </NavLink>
            ))}
        </nav>
      </aside>
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="flex h-12 items-center justify-between border-b border-slate-200 bg-white px-4">
          <span className="font-medium">{health.data?.store_name}</span>
          <div className="flex items-center gap-3">
            <span>{user?.display_name}</span>
            <button
              type="button"
              onClick={() => void logout()}
              className="flex items-center gap-1 rounded px-2 py-1 text-slate-600 hover:bg-slate-100"
            >
              <LogOut size={14} />
              {vi.common.logout}
            </button>
          </div>
        </header>
        <ConnectionBanner />
        <SafetyBanner />
        <main className="min-h-0 flex-1 overflow-auto">
          <Outlet />
        </main>
      </div>
      <Toaster />
    </div>
  );
}
