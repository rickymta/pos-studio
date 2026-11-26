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

// Cổng cố định để khớp `devUrl` trong tauri.conf.json (và danh sách CORS của pos-api).
export default defineConfig(({ command, mode }) => ({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) },
  },
  define:
    command === 'serve' && mode !== 'test'
      ? { 'import.meta.env.VITE_DEV_DEVICE_TOKEN': JSON.stringify(devDeviceToken()) }
      : undefined,
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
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
