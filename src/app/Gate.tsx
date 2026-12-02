import { useQuery } from '@tanstack/react-query';
import { useEffect, useMemo } from 'react';
import { RouterProvider } from 'react-router';
import { LoginPage } from '@/features/auth/LoginPage';
import { compareApi } from '@/features/connect/connectModel';
import { isStaleHealth, noteEpoch } from '@/features/connect/epochFence';
import { IncompatiblePage } from '@/features/connect/IncompatiblePage';
import { PairPage } from '@/features/connect/PairPage';
import {
  Centered,
  NotSetUpScreen,
  StaleServerScreen,
  StoreMismatchScreen,
  UnreachableScreen,
} from '@/features/connect/StatusScreens';
import { SetupPage } from '@/features/setup/SetupPage';
import { SupersededScreen } from '@/features/standby/SupersededScreen';
import { apiVersion } from '@/lib/api/client';
import { EventsBridge } from '@/lib/api/EventsBridge';
import { useApi, useApiControl, useBaseUrl } from '@/lib/api/hooks';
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
 * khác phiên bản → khác cửa hàng (thiết bị khách) → máy chính cũ (rào kỷ nguyên V12: máy chính
 * thấy mình bị thay → màn "bị thay"; thiết bị khách → màn "máy chính cũ") → chưa thiết lập (máy
 * chính: thiết lập; thiết bị khách: báo, vì `/setup` chỉ nhận từ loopback) → thiết bị khách chưa
 * ghép nối → đăng nhập → giao diện chính. "Thiết bị khách" là quầy phụ hoặc điện thoại
 * (`isClientMode`). Mỗi lần đọc được `/health` thì ghi nhận kỷ nguyên máy chính.
 */
export function Gate({ conn }: { conn: Pick<ConnectionInfo, 'mode' | 'store_id'> }) {
  const api = useApi();
  const baseUrl = useBaseUrl();
  const control = useApiControl();
  // Thiết bị khách (quầy phụ, điện thoại): ghép nối, không bao giờ thấy màn thiết lập.
  const counter = isClientMode(conn.mode);
  const hasDevice = useSession((s) => s.deviceToken !== undefined);
  const hasSession = useSession((s) => s.sessionToken !== undefined);
  const health = useQuery({
    queryKey: ['health'],
    queryFn: () => api.get<Health>('/api/v1/health'),
  });
  const retry = () => void health.refetch();
  const h0 = health.data;
  useEffect(() => {
    // Ghi nhận kỷ nguyên của máy chính đang dùng (không ghi máy chính cũ).
    if (h0 && h0.status !== 'superseded' && !(counter && isStaleHealth(h0))) {
      noteEpoch(h0.store_id, h0.main_epoch);
    }
  }, [h0, counter]);

  // "Đang tải" chỉ cho lần hỏi đầu. TanStack đưa query chưa có data về `pending` mỗi lần hỏi lại
  // sau lỗi; nếu hiện "Đang tải" lúc đó thì màn không kết nối được bị dựng lại mỗi lần tự thử
  // (mất hộp "Đổi địa chỉ" đang mở, backoff về 0) — giữ màn lỗi cho tới khi đọc được.
  if (health.isPending && health.errorUpdatedAt === 0) {
    return <Centered>{vi.app.loading}</Centered>;
  }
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
  // Máy chính chỉ tin cờ `superseded` của chính nó; thiết bị khách so cả kỷ nguyên đã thấy.
  if (!counter && h.status === 'superseded') {
    return (
      <SupersededScreen code="MAIN_SUPERSEDED" url={null} onDone={control.refreshConnection} />
    );
  }
  if (counter && isStaleHealth(h)) return <StaleServerScreen url={baseUrl} onRetry={retry} />;
  if (h.setup_required) return counter ? <NotSetUpScreen onRetry={retry} /> : <SetupPage />;
  if (counter && !hasDevice) {
    return <PairPage storeName={h.store_name} storeId={h.store_id} serverUrl={baseUrl} />;
  }
  if (!hasSession) return <LoginPage />;
  return <Authed mode={conn.mode} />;
}
