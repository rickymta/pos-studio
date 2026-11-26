import { useQuery } from '@tanstack/react-query';
import type { Product } from '@/features/catalog/productModel';
import { formatDay } from '@/features/purchasing/purchaseModel';
import { useApi } from '@/lib/api/hooks';
import { formatQty } from '@/lib/format';
import { vi } from '@/locales/vi';
import type { LotStock } from './stockModel';

const t = vi.stock.lots;

const statusCls: Record<LotStock['status'], string> = {
  ok: 'text-emerald-700',
  expiring: 'text-amber-700',
  expired: 'text-red-600',
};

/** Thẻ "Tồn theo lô" của form hàng hoá: các lô còn tồn, hạn gần nhất trước. */
export function LotsTab({ product }: { product: Product }) {
  const api = useApi();
  const lots = useQuery({
    queryKey: ['stock-lots', product.id],
    queryFn: () => api.get<LotStock[]>(`/api/v1/stock/${product.id}/lots`),
  });
  const rows = lots.data ?? [];
  const total = rows.reduce((s, l) => s + l.qty_milli, 0);
  const th = 'px-3 py-2 text-left font-medium text-slate-600';

  if (lots.isPending) return <p className="text-slate-500">{vi.catalog.common.loading}</p>;
  if (lots.isError) return <p className="text-red-600">{vi.catalog.common.loadFailed}</p>;
  if (rows.length === 0) return <p className="text-slate-500">{t.empty}</p>;
  return (
    <table className="w-full border-collapse">
      <thead className="bg-slate-50">
        <tr className="border-b border-slate-200">
          <th className={th}>{t.lotNo}</th>
          <th className={`${th} w-36`}>{t.expiry}</th>
          <th className={`${th} w-36 text-right`}>{t.qty}</th>
          <th className={`${th} w-48`}>{t.status}</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((l) => (
          <tr key={l.lot_id ?? 'none'} data-status={l.status} className="border-b border-slate-100">
            <td className="px-3 py-2">{l.lot_id ? l.lot_no || t.noLotNo : t.notByLot}</td>
            <td className="px-3 py-2">{l.expiry_date ? formatDay(l.expiry_date) : '—'}</td>
            <td className="px-3 py-2 text-right">{formatQty(l.qty_milli, product.base_unit)}</td>
            <td className={`px-3 py-2 ${statusCls[l.status]}`}>
              {l.days_left == null ? '' : `${vi.lotStatus[l.status]} · ${vi.daysLeft(l.days_left)}`}
            </td>
          </tr>
        ))}
      </tbody>
      <tfoot>
        <tr className="font-medium">
          <td className="px-3 py-2" colSpan={2} />
          <td className="px-3 py-2 text-right">{formatQty(total, product.base_unit)}</td>
          <td />
        </tr>
      </tfoot>
    </table>
  );
}
