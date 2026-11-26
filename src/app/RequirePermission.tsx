import type { ReactNode } from 'react';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

export function RequirePermission({ perm, children }: { perm: string; children: ReactNode }) {
  const allowed = useSession((s) => s.permissions.includes(perm));
  if (!allowed) {
    return <div className="p-6 text-slate-500">{vi.common.noPermission}</div>;
  }
  return <>{children}</>;
}
