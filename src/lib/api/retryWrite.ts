import { uuid7 } from '@/lib/uuid7';
import { vi } from '@/locales/vi';
import { ApiError } from './errors';

/** Chờ trước lần gửi lại thứ 1, 2 (ms). */
export const RETRY_DELAYS_MS = [1000, 3000] as const;

/** Mã lỗi chỉ có ở client: đã gửi lại hết lượt mà vẫn lỗi mạng, chưa rõ máy chính đã ghi chưa. */
export const WRITE_UNCERTAIN = 'WRITE_UNCERTAIN';

export interface RetryOptions {
  delays?: readonly number[];
  sleep?: (ms: number) => Promise<void>;
}

const defaultSleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/**
 * Gửi một lệnh ghi cộng dồn (quét kiểm kho, quét / thêm dòng nhập) an toàn khi Wi-Fi chập chờn
 * (RF2): `request_id` sinh **một lần** cho mọi lần gửi, nên máy chính chỉ ghi một lần. Chỉ gửi lại
 * khi `NETWORK_ERROR` (không biết request đã tới chưa); `OFFLINE` (chưa gửi) và lỗi máy chính trả
 * về (`status > 0`) ném ngay. Hết lượt → `ApiError(WRITE_UNCERTAIN)`, bên gọi nên tải lại chứng từ.
 */
export async function sendWithRetry<T>(
  run: (requestId: string) => Promise<T>,
  opts: RetryOptions = {},
): Promise<T> {
  const delays = opts.delays ?? RETRY_DELAYS_MS;
  const sleep = opts.sleep ?? defaultSleep;
  const requestId = uuid7();
  for (let attempt = 0; ; attempt += 1) {
    try {
      return await run(requestId);
    } catch (e) {
      if (!(e instanceof ApiError) || e.code !== 'NETWORK_ERROR') throw e;
      if (attempt >= delays.length) {
        throw new ApiError(WRITE_UNCERTAIN, vi.error.WRITE_UNCERTAIN, 0);
      }
      await sleep(delays[attempt]!);
    }
  }
}
