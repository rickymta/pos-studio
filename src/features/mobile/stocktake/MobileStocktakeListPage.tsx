import { useQuery } from '@tanstack/react-query';
import { ChevronRight, Monitor } from 'lucide-react';
import { Link } from 'react-router';
import { MobilePage } from '@/app/MobileLayout';
import { RequirePermission } from '@/app/RequirePermission';
import type { StocktakePage } from '@/features/stocktake/stocktakeModel';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { formatDate } from '@/lib/format';
import { vi } from '@/locales/vi';

const t = vi.mobile.stocktake;
const COUNTING = { status: 'counting', limit: 50 } as const;

function ListContent() {
  const api = useApi();
  const list = useQuery({
    queryKey: ['stocktakes', { mobile: true, ...COUNTING }],
    queryFn: () => api.get<StocktakePage>('/api/v1/stocktakes', COUNTING),
  });
  const rows = list.data?.items ?? [];

  return (
    <MobilePage>
      <h2 className="mb-2 px-1 text-xs font-medium text-slate-500 uppercase">{t.countingTitle}</h2>
      {list.isPending && <p className="px-1 text-slate-500">{vi.catalog.common.loading}</p>}
      {list.isError && <p className="px-1 text-red-600">{errorMessage(list.error)}</p>}
      {list.isSuccess && rows.length === 0 && <p className="px-1 text-slate-500">{t.empty}</p>}
      <ul className="space-y-2">
        {rows.map((s) => (
          <li key={s.id}>
            <Link
              to={`/stocktakes/${s.id}`}
              className="flex min-h-16 items-center gap-3 rounded-xl bg-white p-3 shadow-sm active:bg-blue-50"
            >
              <span className="min-w-0 flex-1">
                <span className="block font-semibold">{s.code}</span>
                {s.scope_note && (
                  <span className="block break-words text-slate-600">{s.scope_note}</span>
                )}
                <span className="block text-xs text-slate-500">
                  {formatDate(s.created_at)} · {t.progress(s.counted_count, s.line_count)}
                </span>
              </span>
              <ChevronRight size={18} className="shrink-0 text-slate-400" aria-hidden />
            </Link>
          </li>
        ))}
      </ul>
      {/* Không tạo / cân bằng / huỷ phiếu trên điện thoại (A15). */}
      <p className="mt-4 flex items-center gap-2 px-1 text-slate-500">
        <Monitor size={16} className="shrink-0" aria-hidden />
        {t.desktopOnly}
      </p>
    </MobilePage>
  );
}

/** Danh sách phiếu kiểm kho đang kiểm trên điện thoại, chỉ để chọn phiếu mà đếm. */
export function MobileStocktakeListPage() {
  return (
    <RequirePermission perm="stocktake.count">
      <ListContent />
    </RequirePermission>
  );
}
