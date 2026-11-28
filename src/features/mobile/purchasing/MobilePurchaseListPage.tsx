import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ChevronRight, Plus } from 'lucide-react';
import { useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { MobilePage } from '@/app/MobileLayout';
import { RequirePermission } from '@/app/RequirePermission';
import type { Purchase, PurchasePage } from '@/features/purchasing/purchaseModel';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { formatDate, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

const t = vi.mobile.purchase;
const DRAFTS = { status: 'draft', limit: 50 } as const;

function ListContent() {
  const api = useApi();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const locked = useWriteLock();
  const canViewCost = useSession((s) => s.can('product.view_cost'));
  const [creating, setCreating] = useState(false);
  const list = useQuery({
    queryKey: ['purchases', { mobile: true, ...DRAFTS }],
    queryFn: () => api.get<PurchasePage>('/api/v1/purchases', DRAFTS),
  });

  async function create() {
    if (creating || locked) return;
    setCreating(true);
    try {
      const o = await api.post<Purchase>('/api/v1/purchases', {});
      qc.setQueryData(['purchase', o.id], o);
      void qc.invalidateQueries({ queryKey: ['purchases'] });
      void navigate(`/purchases/${o.id}`);
    } catch (e) {
      // Tạo phiếu không gửi lại tự động (không có request_id): lỗi mạng giữa chừng thì có thể
      // phiếu đã được tạo, nên tải lại danh sách cho người dùng xem trước khi bấm lại.
      const uncertain = e instanceof ApiError && e.code === 'NETWORK_ERROR';
      toast.error(uncertain ? t.createUncertain : errorMessage(e));
      if (uncertain || (e instanceof ApiError && e.code === 'OFFLINE')) void list.refetch();
    } finally {
      setCreating(false);
    }
  }

  const rows = list.data?.items ?? [];
  return (
    <MobilePage
      bottom={
        <div className="border-t border-slate-200 p-3">
          <button
            type="button"
            onClick={() => void create()}
            disabled={creating || locked}
            className="flex min-h-12 w-full items-center justify-center gap-2 rounded-lg bg-blue-600 text-base font-medium text-white disabled:opacity-50"
          >
            <Plus size={20} />
            {creating ? t.creating : t.create}
          </button>
        </div>
      }
    >
      <h2 className="mb-2 px-1 text-xs font-medium text-slate-500 uppercase">{t.draftsTitle}</h2>
      {list.isPending && <p className="px-1 text-slate-500">{vi.catalog.common.loading}</p>}
      {list.isError && <p className="px-1 text-red-600">{errorMessage(list.error)}</p>}
      {list.isSuccess && rows.length === 0 && <p className="px-1 text-slate-500">{t.empty}</p>}
      <ul className="space-y-2">
        {rows.map((o) => (
          <li key={o.id}>
            <Link
              to={`/purchases/${o.id}`}
              className="flex min-h-16 items-center gap-3 rounded-xl bg-white p-3 shadow-sm active:bg-blue-50"
            >
              <span className="min-w-0 flex-1">
                <span className="block font-semibold">{o.code}</span>
                <span className="block truncate text-slate-600">
                  {o.supplier_name ?? t.noSupplier}
                </span>
                <span className="block text-xs text-slate-500">
                  {formatDate(o.created_at)} · {t.lineCount(o.line_count)}
                </span>
              </span>
              {canViewCost && o.total != null && (
                <span className="shrink-0 font-medium">{formatVnd(o.total)}</span>
              )}
              <ChevronRight size={18} className="shrink-0 text-slate-400" aria-hidden />
            </Link>
          </li>
        ))}
      </ul>
    </MobilePage>
  );
}

/** Danh sách phiếu nhập nháp trên điện thoại, mới nhất trước; tạo phiếu mới. */
export function MobilePurchaseListPage() {
  return (
    <RequirePermission perm="purchase.create">
      <ListContent />
    </RequirePermission>
  );
}
