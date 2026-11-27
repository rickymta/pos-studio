import { forgetServer } from '@/lib/native';
import { useSession } from '@/stores/session';

/**
 * Quầy phụ bỏ máy chính hiện tại: vỏ xoá token, địa chỉ và chế độ (về màn chọn chế độ), xoá token
 * và phiên trong bộ nhớ. Lỗi của vỏ được ném ra cho nơi gọi báo.
 */
export async function changeServer(refreshConnection: () => void): Promise<void> {
  await forgetServer();
  useSession.getState().clearDevice();
  refreshConnection();
}
