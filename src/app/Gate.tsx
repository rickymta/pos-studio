import { useQuery } from '@tanstack/react-query';
import { useMemo } from 'react';
import { RouterProvider } from 'react-router';
import { LoginPage } from '@/features/auth/LoginPage';
import { compareApi } from '@/features/connect/connectModel';
import { IncompatiblePage } from '@/features/connect/IncompatiblePage';
import { PairPage } from '@/features/connect/PairPage';
import {
  Centered,
  NotSetUpScreen,
  StoreMismatchScreen,
  UnreachableScreen,
} from '@/features/connect/StatusScreens';
import { SetupPage } from '@/features/setup/SetupPage';
import { apiVersion } from '@/lib/api/client';
import { EventsBridge } from '@/lib/api/EventsBridge';
import { useApi, useBaseUrl } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { isClientMode } from '@/lib/native';
import type { ConnectionInfo } from '@/lib/native';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { createMobileRouter } from './mobileRouter';
import { createAppRouter } from './router';

type Health = components['schemas']['HealthResponse'];

/** Giao diện sau đăng nhập; điện thoại có router riêng, chọn theo chế độ thiết bị (A13). */
function Authed({ mode }: { mode: ConnectionInfo['mode'] }) {
  const mobile = mode === 'mobile';
  const router = useMemo(() => (mobile ? createMobileRouter() : createAppRouter()), [mobile]);
  const sessionToken = useSession((s) => s.sessionToken);
  return (
    <>
      <EventsBridge key={sessionToken} />
      <RouterProvider router={router} />
    </>
  );
}

/**
 * Chọn màn theo `/health` và chế độ thiết bị (theo thứ tự): đang tải → không kết nối được →
 * khác phiên bản → khác cửa hàng (thiết bị khách) → chưa thiết lập (máy chính: thiết lập; thiết
 * bị khách: báo, vì `/setup` chỉ nhận từ loopback) → thiết bị khách chưa ghép nối → đăng nhập →
 * giao diện chính. "Thiết bị khách" là quầy phụ hoặc điện thoại (`isClientMode`).
 */
export function Gate({ conn }: { conn: Pick<ConnectionInfo, 'mode' | 'store_id'> }) {
  const api = useApi();
  const baseUrl = useBaseUrl();
  // Thiết bị khách (quầy phụ, điện thoại): ghép nối, không bao giờ thấy màn thiết lập.
  const counter = isClientMode(conn.mode);
  const hasDevice = useSession((s) => s.deviceToken !== undefined);
  const hasSession = useSession((s) => s.sessionToken !== undefined);
  const health = useQuery({
    queryKey: ['health'],
    queryFn: () => api.get<Health>('/api/v1/health'),
  });
  const retry = () => void health.refetch();

  if (health.isPending) return <Centered>{vi.app.loading}</Centered>;
  const h = health.data;
  // Chỉ chặn màn hình khi chưa từng đọc được `/health`. Lần hỏi lại chạy nền mà lỗi (đổi cửa sổ,
  // làm mới cache) vẫn giữ `data`: giữ nguyên giao diện (và hoá đơn đang soạn), để banner mất
  // kết nối + khoá ghi lo phần còn lại (N10).
  if (h === undefined) {
    if (counter) return <UnreachableScreen url={baseUrl} onRetry={retry} />;
    return (
      <Centered>
        <div className="space-y-3">
          <p>{vi.connection.unreachable}</p>
          <button
            type="button"
            onClick={retry}
            className="rounded bg-blue-600 px-4 py-2 text-white"
          >
            {vi.common.retry}
          </button>
        </div>
      </Centered>
    );
  }
  const client = apiVersion();
  if (compareApi(client, h.api_version) !== 'ok') {
    return (
      <IncompatiblePage
        server={h.api_version}
        serverApp={h.app_version}
        client={client}
        onRetry={retry}
      />
    );
  }
  if (counter && conn.store_id && h.store_id && conn.store_id !== h.store_id) {
    return <StoreMismatchScreen storeName={h.store_name} />;
  }
  if (h.setup_required) return counter ? <NotSetUpScreen onRetry={retry} /> : <SetupPage />;
  if (counter && !hasDevice) {
    return <PairPage storeName={h.store_name} storeId={h.store_id} serverUrl={baseUrl} />;
  }
  if (!hasSession) return <LoginPage />;
  return <Authed mode={conn.mode} />;
}
