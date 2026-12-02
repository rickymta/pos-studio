// Rào kỷ nguyên máy chính ở client (V12): nhớ kỷ nguyên cao nhất đã thấy của mỗi cửa hàng (lưu
// cùng `pos.session`), không nói chuyện với máy trả lời kỷ nguyên thấp hơn — đó là máy chính cũ
// còn sống sau khi máy dự phòng đã được nâng.
import type { components } from '@/lib/api/schema';
import { useSession } from '@/stores/session';

type Health = components['schemas']['HealthResponse'];

/** Ghi nhận kỷ nguyên `epoch` của cửa hàng `storeId` (chỉ tăng; thiếu thì bỏ qua). */
export function noteEpoch(storeId: string | null | undefined, epoch: number | null | undefined) {
  if (!storeId || epoch === null || epoch === undefined) return;
  useSession.getState().noteEpoch(storeId, epoch);
}

/** Kỷ nguyên đã thấy của cửa hàng (chưa thấy: `undefined`). */
export function knownEpoch(storeId: string | null | undefined): number | undefined {
  return storeId ? useSession.getState().knownEpoch[storeId] : undefined;
}

/** Máy trả lời kỷ nguyên `epoch` có phải máy chính cũ không (thấp hơn kỷ nguyên đã thấy). */
export function isStale(
  storeId: string | null | undefined,
  epoch: number | null | undefined,
): boolean {
  if (!storeId || epoch === null || epoch === undefined) return false;
  const known = knownEpoch(storeId);
  return known !== undefined && epoch < known;
}

/**
 * `/health` này là của máy chính cũ: tự báo đã bị thay (`status: superseded`) hoặc kỷ nguyên thấp
 * hơn kỷ nguyên đã thấy của cùng cửa hàng.
 */
export function isStaleHealth(h: Health): boolean {
  return h.status === 'superseded' || isStale(h.store_id, h.main_epoch);
}
