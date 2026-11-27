import { useQuery } from '@tanstack/react-query';
import { ArrowLeft, CircleUserRound } from 'lucide-react';
import { useEffect } from 'react';
import type { ReactNode } from 'react';
import { Link, Outlet, useLocation, useMatches } from 'react-router';
import { ConnectionBanner } from '@/components/ConnectionBanner';
import { Toaster } from '@/components/Toaster';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';
import { parentPath } from './mobileNav';
import { useConnection } from '@/stores/connection';
import type { ConnectionStatus } from '@/stores/connection';
import { useSession } from '@/stores/session';

type Health = components['schemas']['HealthResponse'];
type Me = components['schemas']['MeResponse'];

/** `handle` của route điện thoại: tiêu đề trên đầu trang. */
export interface MobileHandle {
  title: string;
}

const t = vi.mobile.layout;

const dotCls: Record<ConnectionStatus, string> = {
  online: 'bg-emerald-500',
  connecting: 'bg-amber-400',
  offline: 'bg-red-500',
};

/**
 * Khung của một trang điện thoại: phần giữa cuộn được, `bottom` (thường là `ScanBar`) dính ở
 * đáy và chừa vùng an toàn.
 */
export function MobilePage({ children, bottom }: { children: ReactNode; bottom?: ReactNode }) {
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className={`min-h-0 flex-1 overflow-y-auto p-3 ${bottom ? '' : 'pb-safe'}`}>
        {children}
      </div>
      {bottom && <div className="shrink-0 bg-white pb-safe">{bottom}</div>}
    </div>
  );
}

/**
 * Bố cục giao diện điện thoại (spec 9.3, A13): đầu trang (nút về, tiêu đề, chấm trạng thái kết
 * nối, nút tài khoản / thiết bị), banner mất kết nối ngay dưới, rồi nội dung. Không có thanh bên.
 * Chừa vùng an toàn trên (tai thỏ) và dưới (thanh điều hướng).
 */
export function MobileLayout() {
  const api = useApi();
  const { pathname } = useLocation();
  const matches = useMatches();
  const status = useConnection((s) => s.status);
  const sessionToken = useSession((s) => s.sessionToken);
  // Cùng key với các màn khác: tên cửa hàng, quyền mới nhất.
  useQuery({ queryKey: ['health'], queryFn: () => api.get<Health>('/api/v1/health') });
  const me = useQuery({
    queryKey: ['me', sessionToken],
    queryFn: () => api.get<Me>('/api/v1/auth/me'),
  });
  useEffect(() => {
    if (me.data) useSession.getState().setMe(me.data);
  }, [me.data]);

  const title =
    [...matches].reverse().map((m) => (m.handle as MobileHandle | undefined)?.title)[0] ??
    vi.mobile.titles.home;
  const atHome = pathname === '/';

  return (
    <div className="flex h-full flex-col bg-slate-100">
      <header className="shrink-0 border-b border-slate-200 bg-white pt-safe">
        <div className="flex h-12 items-center gap-1 px-1">
          {atHome ? (
            <span className="w-2" />
          ) : (
            <Link
              to={parentPath(pathname)}
              aria-label={t.back}
              className="flex h-11 w-11 items-center justify-center rounded-lg text-slate-600 active:bg-slate-100"
            >
              <ArrowLeft size={22} />
            </Link>
          )}
          <h1 className="min-w-0 flex-1 truncate text-base font-semibold">{title}</h1>
          <span
            role="img"
            aria-label={t.status[status]}
            title={t.status[status]}
            data-status={status}
            className={`mx-2 h-2.5 w-2.5 shrink-0 rounded-full ${dotCls[status]}`}
          />
          {pathname !== '/more' && (
            <Link
              to="/more"
              aria-label={t.more}
              className="flex h-11 w-11 items-center justify-center rounded-lg text-slate-600 active:bg-slate-100"
            >
              <CircleUserRound size={22} />
            </Link>
          )}
        </div>
      </header>
      <ConnectionBanner />
      <main className="flex min-h-0 flex-1 flex-col">
        <Outlet />
      </main>
      <Toaster />
    </div>
  );
}
