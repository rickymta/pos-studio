import { vi } from '@/locales/vi';

export class ApiError extends Error {
  code: string;
  status: number;
  details?: unknown;

  constructor(code: string, message: string, status: number, details?: unknown) {
    super(message);
    this.name = 'ApiError';
    this.code = code;
    this.status = status;
    this.details = details;
  }
}

/** Số giây còn bị khoá đăng nhập (`LOGIN_LOCKED`), nếu có. */
export function retryAfterSecs(e: unknown): number | undefined {
  if (!(e instanceof ApiError) || e.code !== 'LOGIN_LOCKED') return undefined;
  const d = e.details as { retry_after_secs?: unknown } | undefined;
  return typeof d?.retry_after_secs === 'number' ? d.retry_after_secs : undefined;
}

/**
 * Lỗi kiểm tra dữ liệu: đúng nguyên văn `reason` của máy chính (vd. "huỷ phiếu trả TH000002
 * trước"), không kèm tiền tố tên trường; lỗi khác như [`errorMessage`].
 */
export function reasonMessage(e: unknown): string {
  if (e instanceof ApiError && e.code === 'VALIDATION_FAILED') {
    const r = (e.details as { reason?: unknown } | undefined)?.reason;
    if (typeof r === 'string' && r !== '') return r;
  }
  return errorMessage(e);
}

/** Request ghi bị client từ chối vì mất kết nối (chưa gửi đi). */
export function isOffline(e: unknown): boolean {
  return e instanceof ApiError && e.code === 'OFFLINE';
}

/**
 * Lỗi của một lần gửi chứng từ idempotent (id client) cho biết chắc máy chính **chưa ghi gì**: lỗi
 * 4xx, trừ 401/403 khi lần gửi trước còn chưa rõ kết quả (máy chính từ chối trước khi xét id, nên
 * phiếu có thể đã ghi ở lần trước). Lỗi mạng / 5xx là chưa rõ kết quả.
 *
 * `OFFLINE` (client chưa gửi) và 503 `SERVER_SHUTTING_DOWN` (máy chính từ chối trước khi chạm
 * DB) cũng là chưa ghi, trừ khi lần gửi trước còn chưa rõ kết quả (RF4): khi đó tab vẫn khoá.
 */
export function definitelyNotSaved(e: unknown, earlierUnknown: boolean): boolean {
  if (!(e instanceof ApiError)) return false;
  if (
    e.code === 'OFFLINE' ||
    (e.status === 503 && (e.code === 'SERVER_SHUTTING_DOWN' || e.code === 'SERVER_MAINTENANCE'))
  ) {
    return !earlierUnknown;
  }
  if (e.status < 400 || e.status >= 500) return false;
  return !(earlierUnknown && (e.status === 401 || e.status === 403));
}

/** Mã lỗi mà giao diện luôn dùng câu của mình thay cho thông báo của máy chính. */
const LOCAL_MESSAGES = [
  'LAST_OWNER',
  'BUILTIN_ROLE_LOCKED',
  'OFFLINE',
  'SERVER_SHUTTING_DOWN',
  'SERVER_MAINTENANCE',
  'DEVICE_REVOKED',
] as const;

/** Thông báo tiếng Việt để hiển thị cho người dùng. */
export function errorMessage(e: unknown): string {
  if (e instanceof ApiError && (LOCAL_MESSAGES as readonly string[]).includes(e.code)) {
    return vi.error[e.code as (typeof LOCAL_MESSAGES)[number]];
  }
  return e instanceof ApiError && e.message ? e.message : vi.error.unknown;
}
