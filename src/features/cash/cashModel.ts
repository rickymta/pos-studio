import { useQuery } from '@tanstack/react-query';
import { docLink } from '@/features/stock/stockModel';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { formatVnd } from '@/lib/format';
import { useSession } from '@/stores/session';

export type Shift = components['schemas']['ShiftDto'];
export type ShiftPage = components['schemas']['ShiftPage'];
export type CashBook = components['schemas']['CashBookDto'];
export type CashBookEntry = components['schemas']['CashBookEntryDto'];
export type CashEntry = components['schemas']['CashEntryDto'];
export type PayMethod = components['schemas']['PayMethodDto'];
export type CashSource = components['schemas']['CashSourceDto'];

/** Ca đang mở của quầy này (`null` khi chưa mở); chỉ hỏi khi có quyền `cash.shift`. */
export function useCurrentShift() {
  const api = useApi();
  const canShift = useSession((s) => s.can('cash.shift'));
  return useQuery({
    queryKey: ['shift-current'],
    queryFn: () => api.get<Shift | null>('/api/v1/shifts/current'),
    enabled: canShift,
  });
}

/**
 * Link chứng từ gốc của một dòng sổ quỹ: như [`docLink`], thêm thu nợ khách (`customer` → ngăn
 * chi tiết khách) và nộp quỹ cuối ca (`shift` → chi tiết ca).
 */
export function cashRefLink(refType?: string | null, refId?: string | null): string | null {
  if (!refId) return null;
  if (refType === 'customer') return `/customers?id=${encodeURIComponent(refId)}`;
  if (refType === 'shift') return `/shifts?id=${encodeURIComponent(refId)}`;
  return docLink(refType, refId);
}

/** Chênh lệch tiền đếm − tiền phải có: đỏ khi thiếu, xanh khi thừa; số dương có dấu `+`. */
export function diffView(diff: number): { text: string; cls: string } {
  if (diff < 0) return { text: formatVnd(diff), cls: 'text-red-600' };
  if (diff > 0) return { text: `+${formatVnd(diff)}`, cls: 'text-emerald-600' };
  return { text: formatVnd(0), cls: 'text-slate-700' };
}
