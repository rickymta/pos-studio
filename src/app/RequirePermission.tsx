import type { ReactNode } from 'react';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

/** Chỉ hiện `children` khi có quyền `perm`; truyền mảng thì có một trong các quyền là đủ. */
export function RequirePermission({
  perm,
  children,
}: {
  perm: string | readonly string[];
  children: ReactNode;
}) {
  const allowed = useSession((s) =>
    (typeof perm === 'string' ? [perm] : perm).some((p) => s.can(p)),
  );
  if (!allowed) {
    return <div className="p-6 text-slate-500">{vi.common.noPermission}</div>;
  }
  return <>{children}</>;
}
