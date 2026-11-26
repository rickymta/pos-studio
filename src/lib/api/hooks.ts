import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { createContext, createElement, useContext, useEffect, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { createApiClient } from './client';
import type { ApiClient } from './client';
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

/** Cung cấp client theo `baseUrl`; chặn toàn bộ giao diện khi máy chính khác phiên bản API. */
export function ApiProvider({ baseUrl, children }: { baseUrl: string; children: ReactNode }) {
  const [queryClient] = useState(createQueryClient);
  const [mismatch, setMismatch] = useState<string | null>(null);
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
      }),
    [baseUrl],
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
      ? createElement(
          'div',
          { className: 'flex h-screen items-center justify-center p-8 text-center text-lg' },
          vi.versionMismatch(mismatch),
        )
      : children;

  return createElement(
    QueryClientProvider,
    { client: queryClient },
    createElement(
      BaseUrlContext.Provider,
      { value: baseUrl },
      createElement(ApiContext.Provider, { value: client }, body),
    ),
  );
}
