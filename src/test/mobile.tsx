/* eslint-disable react-refresh/only-export-components -- tiện ích test, không có fast refresh */
// Tiện ích test cho giao diện điện thoại: phiên đăng nhập, API giả, dựng router điện thoại.
import { useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import type { QueryClient } from '@tanstack/react-query';
import { render } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { vi } from 'vitest';
import { mobileRoutes } from '@/app/mobileRouter';
import { ApiProvider } from '@/lib/api/hooks';
import { useSession } from '@/stores/session';

export function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

export const notFound = () => json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' });

export const HEALTH = {
  api_version: '1',
  app_version: '0.1.0',
  setup_required: false,
  store_id: 's1',
  store_name: 'Tạp hoá Mẫu',
};

/** Đăng nhập giả với các quyền cho trước. */
export function loginAs(permissions: string[], name = 'Thủ kho', role = 'Thủ kho') {
  useSession.getState().setDevice('dev-token', 'Điện thoại');
  useSession.getState().setLogin({
    // Header chỉ nhận ASCII.
    session_token: `s-${encodeURIComponent(name)}`,
    permissions,
    user: {
      id: `u-${name}`,
      username: name,
      display_name: name,
      role_id: 'r',
      role_name: role,
      active: true,
      has_pin: true,
    },
  });
}

export interface Call {
  method: string;
  path: string;
  query: URLSearchParams;
  body?: unknown;
}

export type Handler = (call: Call) => Response | Promise<Response> | undefined;

/**
 * `fetch` giả: `handler` trả `undefined` thì dùng mặc định (`/health`, `/auth/me` theo phiên
 * hiện tại, còn lại 404). Trả về danh sách lời gọi.
 */
export function stubApi(handler: Handler = () => undefined): Call[] {
  const calls: Call[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input));
      const method = init?.method ?? 'GET';
      const body =
        typeof init?.body === 'string'
          ? (JSON.parse(init.body) as unknown)
          : init?.body instanceof FormData
            ? init.body
            : undefined;
      const call = { method, path: url.pathname, query: url.searchParams, body };
      calls.push(call);
      const out = await handler(call);
      if (out) return out;
      const key = `${method} ${url.pathname}`;
      if (key === 'GET /api/v1/health') return json(200, HEALTH);
      if (key === 'GET /api/v1/auth/me') {
        const s = useSession.getState();
        return json(200, {
          user: s.user,
          permissions: s.permissions,
          device: { id: 'd1', name: 'Điện thoại', kind: 'mobile' },
        });
      }
      if (key === 'POST /api/v1/auth/logout') return new Response(null, { status: 204 });
      return notFound();
    }),
  );
  return calls;
}

/** Giữ QueryClient của `ApiProvider` để test làm mới query như khi có sự kiện. */
export const clients: { qc?: QueryClient } = {};
function GrabClient() {
  const qc = useQueryClient();
  useEffect(() => {
    clients.qc = qc;
  }, [qc]);
  return null;
}

/** Dựng giao diện điện thoại (MobileLayout + route) ở `path`. */
export function renderMobile(path = '/') {
  const router = createMemoryRouter(mobileRoutes, { initialEntries: [path] });
  const view = render(
    <ApiProvider baseUrl="http://10.0.0.5:47615" mode="mobile">
      <GrabClient />
      <RouterProvider router={router} />
    </ApiProvider>,
  );
  return { ...view, router };
}
