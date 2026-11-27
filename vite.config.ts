import { readFileSync } from 'node:fs';
import { fileURLToPath, URL } from 'node:url';
import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

/** Token thiết bị do `pnpm seed` ghi ra; chỉ dùng khi `pnpm dev` chạy trên trình duyệt. */
function devDeviceToken(): string {
  try {
    return readFileSync(new URL('./.devdata/device-token.txt', import.meta.url), 'utf8').trim();
  } catch {
    return '';
  }
}

/** Bản ứng dụng gửi kèm request (`X-Pos-App-Version`) và `hello` WS. */
function appVersion(): string {
  const pkg = JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf8')) as {
    version: string;
  };
  return pkg.version;
}

/** `tauri android dev` đặt địa chỉ LAN của máy dev để điện thoại tải giao diện và HMR. */
const tauriDevHost = process.env.TAURI_DEV_HOST;

// Cổng cố định để khớp `devUrl` trong tauri.conf.json (và danh sách CORS của pos-api).
export default defineConfig(({ command, mode }) => ({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) },
  },
  define: {
    'import.meta.env.VITE_APP_VERSION': JSON.stringify(appVersion()),
    ...(command === 'serve' && mode !== 'test'
      ? { 'import.meta.env.VITE_DEV_DEVICE_TOKEN': JSON.stringify(devDeviceToken()) }
      : {}),
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: tauriDevHost || false,
    hmr: tauriDevHost ? { protocol: 'ws', host: tauriDevHost, port: 1421 } : undefined,
    watch: { ignored: ['**/src-tauri/**', '**/crates/**', '**/target/**', '**/.devdata/**'] },
  },
  build: { target: 'es2022', sourcemap: false },
  test: {
    globals: true,
    environment: 'jsdom',
    setupFiles: ['./src/test/setup.ts'],
    include: ['src/**/*.test.{ts,tsx}'],
  },
}));
