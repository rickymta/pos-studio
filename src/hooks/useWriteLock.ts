import { useConnection } from '@/stores/connection';

/** `true` khi mất kết nối với máy chính: khoá các nút ghi chính (N10). */
export function useWriteLock(): boolean {
  return useConnection((s) => s.status === 'offline');
}
