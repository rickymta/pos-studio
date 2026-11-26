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

/** Thông báo tiếng Việt để hiển thị cho người dùng. */
export function errorMessage(e: unknown): string {
  if (e instanceof ApiError && (e.code === 'LAST_OWNER' || e.code === 'BUILTIN_ROLE_LOCKED')) {
    return vi.error[e.code];
  }
  return e instanceof ApiError && e.message ? e.message : vi.error.unknown;
}
