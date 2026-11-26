import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { isTauri } from '@tauri-apps/api/core';
import { App } from '@/app/App';
import { useSession } from '@/stores/session';
import './index.css';

// `pnpm seed` tạo cửa hàng không qua màn setup, nên trình duyệt chưa có token thiết bị máy chính:
// khi chạy dev trên trình duyệt thì dùng token vite đọc từ `.devdata/device-token.txt`.
const devDeviceToken: string | undefined =
  import.meta.env.DEV && !isTauri() ? import.meta.env.VITE_DEV_DEVICE_TOKEN : undefined;
if (devDeviceToken && useSession.getState().deviceToken !== devDeviceToken) {
  useSession.getState().setDevice(devDeviceToken);
  useSession.getState().clearSession();
}

const rootClient = new QueryClient();

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <QueryClientProvider client={rootClient}>
      <App />
    </QueryClientProvider>
  </StrictMode>,
);
