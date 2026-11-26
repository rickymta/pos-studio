import { vi } from '@/locales/vi';
import { RequirePermission } from './RequirePermission';

/** Trang tạm cho các mục sẽ được hiện thực ở các task sau. */
export function Placeholder({ perm, title }: { perm: string; title: string }) {
  return (
    <RequirePermission perm={perm}>
      <div className="p-6">
        <h1 className="text-lg font-semibold">{title}</h1>
        <p className="mt-2 text-slate-500">{vi.common.underConstruction}</p>
      </div>
    </RequirePermission>
  );
}
