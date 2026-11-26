import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { createContext, createElement, useContext, useMemo, useState } from 'react';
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

export function useApi(): ApiClient {
  const c = useContext(ApiContext);
  if (!c) throw new Error('useApi phải nằm trong ApiProvider');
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
    createElement(ApiContext.Provider, { value: client }, body),
  );
}
