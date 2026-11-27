import type { ApiClient } from '@/lib/api/client';
import { useSession } from '@/stores/session';

/** Đăng xuất: báo máy chính (phiên có thể đã hết hạn, bỏ qua lỗi) rồi xoá phiên cục bộ. */
export async function logout(api: ApiClient): Promise<void> {
  try {
    await api.post('/api/v1/auth/logout');
  } catch {
    // Phiên có thể đã hết hạn; vẫn xoá phiên cục bộ.
  }
  useSession.getState().clearSession();
}

/** Trang cha để nút về đi tới: `/purchases/abc` → `/purchases`, `/lookup` → `/`. */
export function parentPath(pathname: string): string {
  const parts = pathname.split('/').filter(Boolean);
  parts.pop();
  return `/${parts.join('/')}`;
}
