import { QueryClient, QueryClientContext, QueryClientProvider } from '@tanstack/react-query';
import { createContext, createElement, useContext, useEffect, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { IncompatiblePage } from '@/features/connect/IncompatiblePage';
import { clearDeviceCredentials, isClientMode } from '@/lib/native';
import type { DeviceMode } from '@/lib/native';
import { isWriteLocked, useConnection } from '@/stores/connection';
import { useSession } from '@/stores/session';
import { apiVersion, createApiClient } from './client';
import type { ApiClient, VersionMismatch } from './client';
import { ApiError } from './errors';

export function createQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: 30_000,
        retry: (count, err) =>
          !(err instanceof ApiError && err.status >= 400 && err.status < 500) && count < 1,
      },
    },
  });
}

const ApiContext = createContext<ApiClient | null>(null);
const BaseUrlContext = createContext<string>('');

/** Việc mà phần bên trong (`EventsBridge`, màn hình) nhờ `ApiProvider` làm. */
export interface ApiControl {
  /** Chế độ của thiết bị này (`null` khi chưa chọn hoặc không rõ, vd. test). */
  mode: DeviceMode | null;
  /** Đọc lại thông tin kết nối của vỏ (`['connection']` ở QueryClient gốc): đổi địa chỉ / token. */
  refreshConnection: () => void;
  /** Máy chính khác phiên bản API: chặn toàn bộ giao diện. */
  reportIncompatible: (info: VersionMismatch) => void;
  /** Thiết bị bị thu hồi: xoá token (vỏ + session), về màn ghép nối. */
  deviceRevoked: () => void;
  /**
   * Máy chính không nhận ra token thiết bị (`DEVICE_UNKNOWN`, WS 4404). Thiết bị khách: xoá token, về
   * màn ghép nối kèm lời giải thích. Máy chính: bỏ phiên và đọc lại kết nối (vỏ tự cấp lại token
   * máy chính khi token đang lưu không còn đúng, N3).
   */
  deviceUnknown: () => void;
}

const ApiControlContext = createContext<ApiControl>({
  mode: null,
  refreshConnection: () => {},
  reportIncompatible: () => {},
  deviceRevoked: () => {},
  deviceUnknown: () => {},
});

export function useApiControl(): ApiControl {
  return useContext(ApiControlContext);
}

/** Địa chỉ máy chính, để dựng URL ảnh (`<img src>` không đi qua `ApiClient`). */
export function useBaseUrl(): string {
  return useContext(BaseUrlContext);
}

/** URL ảnh sản phẩm; endpoint ảnh không cần xác thực. */
export function imageUrl(baseUrl: string, id: string, size: 'thumb' | 'full'): string {
  return `${baseUrl.replace(/\/+$/, '')}/api/v1/images/${id}?size=${size}`;
}

export function useApi(): ApiClient {
  const c = useContext(ApiContext);
  if (!c) throw new Error('useApi must be used inside ApiProvider');
  return c;
}

/**
 * Cung cấp client theo `baseUrl`; chặn toàn bộ giao diện khi máy chính khác phiên bản API. Request
 * ghi bị từ chối (`OFFLINE`) khi mất kết nối; 401 `DEVICE_REVOKED` xoá token thiết bị.
 */
export function ApiProvider({
  baseUrl,
  mode = null,
  children,
}: {
  baseUrl: string;
  mode?: DeviceMode | null;
  children: ReactNode;
}) {
  const [queryClient] = useState(createQueryClient);
  // QueryClient gốc (giữ `['connection']`); test có thể không có.
  const rootClient = useContext(QueryClientContext);
  const [mismatch, setMismatch] = useState<VersionMismatch | null>(null);

  const control = useMemo<ApiControl>(() => {
    const refreshConnection = () => {
      void rootClient?.invalidateQueries({ queryKey: ['connection'] });
    };
    return {
      mode,
      refreshConnection,
      reportIncompatible: setMismatch,
      deviceRevoked: () => {
        useSession.getState().markDeviceRevoked();
        void clearDeviceCredentials()
          .catch(() => {})
          .finally(refreshConnection);
      },
      deviceUnknown: () => {
        if (!isClientMode(mode)) {
          useSession.getState().clearSession();
          refreshConnection();
          return;
        }
        useSession.getState().markDeviceUnknown();
        void clearDeviceCredentials()
          .catch(() => {})
          .finally(refreshConnection);
      },
    };
  }, [mode, rootClient]);

  const client = useMemo(
    () =>
      createApiClient({
        baseUrl,
        getTokens: () => {
          const s = useSession.getState();
          return { device: s.deviceToken, session: s.sessionToken };
        },
        onUnauthenticated: () => useSession.getState().clearSession(),
        onVersionMismatch: setMismatch,
        onDeviceRevoked: control.deviceRevoked,
        onDeviceUnknown: control.deviceUnknown,
        isWriteLocked,
        onMaintenance: () => useConnection.getState().noteMaintenance(),
      }),
    [baseUrl, control],
  );

  // Phiên đổi/kết thúc: bỏ toàn bộ cache để người dùng sau không thấy dữ liệu của người trước.
  useEffect(
    () =>
      useSession.subscribe((s, prev) => {
        if (prev.sessionToken && prev.sessionToken !== s.sessionToken) queryClient.clear();
      }),
    [queryClient],
  );

  const body =
    mismatch !== null
      ? createElement(IncompatiblePage, {
          server: mismatch.server,
          serverApp: mismatch.serverApp,
          client: apiVersion(),
          // Dựng lại phần bên trong: request / kênh sự kiện kế tiếp còn lệch thì lại báo.
          onRetry: () => {
            setMismatch(null);
            void queryClient.invalidateQueries();
          },
        })
      : children;

  return createElement(
    QueryClientProvider,
    { client: queryClient },
    createElement(
      BaseUrlContext.Provider,
      { value: baseUrl },
      createElement(
        ApiControlContext.Provider,
        { value: control },
        createElement(ApiContext.Provider, { value: client }, body),
      ),
    ),
  );
}
