import { useInfiniteQuery } from '@tanstack/react-query';
import { Link } from 'react-router';
import { btnSecondary } from '@/components/styles';
import type { Product } from '@/features/catalog/productModel';
import { formatDay } from '@/features/purchasing/purchaseModel';
import { useApi } from '@/lib/api/hooks';
import { formatDateTime, formatQty, formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { docLink } from './stockModel';
import type { LedgerEntry, LedgerPage } from './stockModel';

const t = vi.stock.ledger;
const PAGE_SIZE = 50;

function lotText(e: LedgerEntry): string {
  if (!e.lot_no && !e.expiry_date) return '';
  return [e.lot_no, e.expiry_date && formatDay(e.expiry_date)].filter(Boolean).join(' · ');
}

/** Thẻ "Thẻ kho" của form hàng hoá: phát sinh mới nhất trước, có tải thêm. */
export function LedgerTab({ product }: { product: Product }) {
  const api = useApi();
  const canViewCost = useSession((s) => s.can('product.view_cost'));
  const list = useInfiniteQuery({
    queryKey: ['stock-ledger', product.id],
    queryFn: ({ pageParam }) =>
      api.get<LedgerPage>(`/api/v1/stock/${product.id}/ledger`, {
        cursor: pageParam,
        limit: PAGE_SIZE,
      }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (p) => p.next_cursor ?? undefined,
  });
  const rows = list.data?.pages.flatMap((p) => p.items) ?? [];
  const th = 'px-3 py-2 text-left font-medium text-slate-600';
  const unit = product.base_unit;

  return (
    <div>
      <table className="w-full border-collapse">
        <thead className="bg-slate-50">
          <tr className="border-b border-slate-200">
            <th className={`${th} w-40`}>{t.time}</th>
            <th className={`${th} w-40`}>{t.kind}</th>
            <th className={`${th} w-32`}>{t.doc}</th>
            <th className={th}>{t.lot}</th>
            <th className={`${th} w-32 text-right`}>{t.change}</th>
            <th className={`${th} w-32 text-right`}>{t.balance}</th>
            {canViewCost && <th className={`${th} w-36 text-right`}>{t.value}</th>}
          </tr>
        </thead>
        <tbody>
          {rows.map((e) => {
            const to = docLink(e.ref_type, e.ref_id);
            return (
              <tr key={e.id} className="border-b border-slate-100">
                <td className="px-3 py-2">{formatDateTime(e.created_at)}</td>
                <td className="px-3 py-2">{vi.movementKind[e.kind] ?? e.kind}</td>
                <td className="px-3 py-2 font-mono text-xs">
                  {e.ref_code &&
                    (to ? (
                      <Link to={to} className="text-blue-700 hover:underline">
                        {e.ref_code}
                      </Link>
                    ) : (
                      e.ref_code
                    ))}
                </td>
                <td className="px-3 py-2">{lotText(e)}</td>
                <td
                  className={`px-3 py-2 text-right ${
                    e.qty_delta_milli < 0 ? 'text-red-600' : 'text-emerald-700'
                  }`}
                >
                  {`${e.qty_delta_milli > 0 ? '+' : ''}${formatQty(e.qty_delta_milli, unit)}`}
                </td>
                <td className="px-3 py-2 text-right">{formatQty(e.balance_after_milli, unit)}</td>
                {canViewCost && (
                  <td className="px-3 py-2 text-right">
                    {e.value_delta == null ? '—' : formatVnd(e.value_delta)}
                  </td>
                )}
              </tr>
            );
          })}
        </tbody>
      </table>
      {list.isPending && <p className="p-3 text-slate-500">{vi.catalog.common.loading}</p>}
      {list.isError && <p className="p-3 text-red-600">{vi.catalog.common.loadFailed}</p>}
      {!list.isPending && !list.isError && rows.length === 0 && (
        <p className="p-3 text-slate-500">{t.empty}</p>
      )}
      {list.hasNextPage && (
        <div className="p-3 text-center">
          <button
            type="button"
            onClick={() => void list.fetchNextPage()}
            disabled={list.isFetchingNextPage}
            className={btnSecondary}
          >
            {vi.catalog.common.loadMore}
          </button>
        </div>
      )}
    </div>
  );
}
