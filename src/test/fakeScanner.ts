// Plugin barcode-scanner giả cho test: `scan()` chờ tới khi test gọi `emit` / `fail`, `cancel()`
// từ chối lần quét đang chờ bằng "cancelled" (như bản Android).
import { vi } from 'vitest';

type Pending = { resolve: (v: unknown) => void; reject: (e: unknown) => void };

export function createFakeScanner() {
  let pending: Pending | null = null;
  const fake = {
    scan: vi.fn(
      // eslint-disable-next-line @typescript-eslint/no-unused-vars
      (_opts?: unknown) =>
        new Promise((resolve, reject) => {
          pending = { resolve, reject };
        }),
    ),
    cancel: vi.fn(() => {
      pending?.reject('cancelled');
      pending = null;
      return Promise.resolve();
    }),
    checkPermissions: vi.fn(() => Promise.resolve('granted' as string)),
    requestPermissions: vi.fn(() => Promise.resolve('granted' as string)),
    openAppSettings: vi.fn(() => Promise.resolve()),
    /** Có lần quét đang chờ không. */
    get scanning() {
      return pending !== null;
    },
    emit(content: string) {
      const p = pending;
      pending = null;
      p?.resolve({ content, format: 'EAN_13', bounds: null });
    },
    fail(err: unknown) {
      const p = pending;
      pending = null;
      p?.reject(err);
    },
    reset() {
      pending = null;
      fake.scan.mockClear();
      fake.cancel.mockClear();
      fake.checkPermissions.mockReset();
      fake.checkPermissions.mockResolvedValue('granted');
      fake.requestPermissions.mockReset();
      fake.requestPermissions.mockResolvedValue('granted');
      fake.openAppSettings.mockClear();
    },
  };
  return fake;
}

/** Một bản dùng chung: `vi.mock('@tauri-apps/plugin-barcode-scanner', () => import(...))`. */
export const fakeScanner = createFakeScanner();
