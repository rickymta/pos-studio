import { Camera, ClipboardCheck, PackagePlus, ScanSearch } from 'lucide-react';
import { Link } from 'react-router';
import { MobilePage } from '@/app/MobileLayout';
import { logout } from '@/app/mobileNav';
import { useApi } from '@/lib/api/hooks';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

const t = vi.mobile.home;

/** Các việc trên điện thoại (spec 9.3), mỗi việc hiện khi người dùng có quyền tương ứng. */
const MOBILE_TASKS = [
  { to: '/lookup', perm: 'product.view', label: t.lookup, desc: t.lookupDesc, icon: ScanSearch },
  {
    to: '/purchases',
    perm: 'purchase.create',
    label: t.purchase,
    desc: t.purchaseDesc,
    icon: PackagePlus,
  },
  {
    to: '/stocktakes',
    perm: 'stocktake.count',
    label: t.stocktake,
    desc: t.stocktakeDesc,
    icon: ClipboardCheck,
  },
  { to: '/photos', perm: 'product.edit', label: t.photos, desc: t.photosDesc, icon: Camera },
] as const;

/** Màn "Chọn việc" sau khi đăng nhập trên điện thoại: bốn ô lớn theo quyền. */
export function HomePage() {
  const api = useApi();
  const user = useSession((s) => s.user);
  const allowed = useSession((s) =>
    MOBILE_TASKS.filter((x) => s.can(x.perm))
      .map((x) => x.to)
      .join('|'),
  );
  const tasks = MOBILE_TASKS.filter((x) => allowed.split('|').includes(x.to));

  if (tasks.length === 0) {
    return (
      <MobilePage>
        <div className="space-y-4 rounded-xl bg-white p-5 text-center shadow-sm">
          <p className="text-base font-medium">{t.noTasks}</p>
          <p className="text-slate-500">{t.noTasksHint}</p>
          <button
            type="button"
            onClick={() => void logout(api)}
            className="min-h-11 w-full rounded-lg bg-blue-600 px-4 font-medium text-white"
          >
            {vi.common.logout}
          </button>
        </div>
      </MobilePage>
    );
  }

  return (
    <MobilePage>
      {user && <p className="mb-3 px-1 text-slate-600">{t.hello(user.display_name)}</p>}
      <nav className="grid grid-cols-2 gap-3">
        {tasks.map(({ to, label, desc, icon: Icon }) => (
          <Link
            key={to}
            to={to}
            className="flex min-h-36 flex-col justify-between rounded-xl bg-white p-4 shadow-sm active:bg-blue-50"
          >
            <Icon size={32} className="text-blue-600" aria-hidden />
            <span>
              <span className="block text-base font-semibold">{label}</span>
              <span className="block text-xs text-slate-500">{desc}</span>
            </span>
          </Link>
        ))}
      </nav>
    </MobilePage>
  );
}
