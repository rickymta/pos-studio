import { useQuery } from '@tanstack/react-query';
import { LogOut } from 'lucide-react';
import { MobilePage } from '@/app/MobileLayout';
import { logout } from '@/app/mobileNav';
import { ChangeAddressButton } from '@/features/connect/ChangeAddressDialog';
import { ThisDeviceSection } from '@/features/settings/ThisDeviceSection';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

type Health = components['schemas']['HealthResponse'];

const t = vi.mobile.more;

/**
 * Tài khoản và thiết bị trên điện thoại: người dùng, cửa hàng, "Thiết bị này", "Đổi địa chỉ máy
 * chính (giữ ghép nối)" (điện thoại không tự tìm lại máy chính qua mDNS, A8 / V20), đăng xuất.
 */
export function MorePage() {
  const api = useApi();
  const user = useSession((s) => s.user);
  const health = useQuery({
    queryKey: ['health'],
    queryFn: () => api.get<Health>('/api/v1/health'),
  });
  const rows: [string, string][] = [
    [t.user, user?.display_name ?? ''],
    [t.role, user?.role_name ?? ''],
    [t.store, health.data?.store_name ?? ''],
  ];

  return (
    <MobilePage>
      <div className="space-y-3">
        <dl className="grid grid-cols-[8.5rem_1fr] gap-x-2 gap-y-1 rounded-lg bg-white p-4 shadow-sm">
          {rows.map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-slate-500">{k}</dt>
              <dd className="min-w-0 break-words">{v}</dd>
            </div>
          ))}
        </dl>
        <ThisDeviceSection compact />
        <ChangeAddressButton className="min-h-12 w-full rounded-lg border border-slate-300 bg-white text-base font-medium text-blue-700" />
        <button
          type="button"
          onClick={() => void logout(api)}
          className="flex min-h-12 w-full items-center justify-center gap-2 rounded-lg border border-slate-300 bg-white text-base font-medium text-red-700"
        >
          <LogOut size={18} />
          {vi.common.logout}
        </button>
      </div>
    </MobilePage>
  );
}
