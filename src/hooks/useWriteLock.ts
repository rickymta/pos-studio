import { useConnection } from '@/stores/connection';

/**
 * `true` khi mất kết nối với máy chính hoặc máy chính đang khôi phục dữ liệu: khoá các nút ghi
 * chính (N10, M7).
 */
export function useWriteLock(): boolean {
  return useConnection((s) => s.status === 'offline' || s.maintenance);
}
