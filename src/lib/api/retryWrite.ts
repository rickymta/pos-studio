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
 * khi `NETWORK_ERROR` (không biết request đã tới chưa); ở lần gửi **đầu**, `OFFLINE` (chưa gửi) và
 * lỗi máy chính trả về (`status > 0`) ném nguyên. Hết lượt → `ApiError(WRITE_UNCERTAIN)`, bên gọi
 * nên tải lại chứng từ.
 *
 * Một khi đã có lần `NETWORK_ERROR`, mọi lỗi sau đó cũng là `WRITE_UNCERTAIN`: lần đầu có thể đã
 * ghi, còn lỗi sau (`OFFLINE` của khoá ghi, 401, 503 đang tắt, hay 4xx vì phiếu vừa bị cân bằng /
 * hoàn thành — máy chính kiểm trạng thái phiếu **trước** khi xét `request_id`) không cho biết gì về
 * lần đầu. Báo "chưa lưu" lúc đó thì người dùng làm lại với id mới → đếm / gộp hai lần.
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
      const network = e instanceof ApiError && e.code === 'NETWORK_ERROR';
      if (!network) {
        // Lần trước (attempt > 0) đã lỗi mạng: chưa rõ kết quả, bất kể lỗi lần này là gì.
        if (attempt > 0) throw uncertain(e);
        throw e;
      }
      if (attempt >= delays.length) throw uncertain(e);
      await sleep(delays[attempt]!);
    }
  }
}

function uncertain(cause: unknown): ApiError {
  return new ApiError(WRITE_UNCERTAIN, vi.error.WRITE_UNCERTAIN, 0, { cause });
}
