import { getConnection } from '@/lib/native';
import type { ConnectionInfo } from '@/lib/native';
import { useSession } from '@/stores/session';

/**
 * Đọc thông tin kết nối của vỏ. Token thiết bị do vỏ giữ (`device.json`, trình duyệt:
 * `pos.devCredentials`) là nguồn đúng: khác token trong phiên webview (vd. máy chính vừa được cấp
 * lại token khi mất file, hay mất dữ liệu WebView2) thì nạp vào phiên trước khi dựng giao diện.
 */
export async function loadConnection(): Promise<ConnectionInfo> {
  const info = await getConnection();
  const token = info.device_token;
  if (token && token !== useSession.getState().deviceToken) {
    useSession.getState().setDevice(token);
  }
  return info;
}
