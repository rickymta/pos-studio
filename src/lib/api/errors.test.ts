import { ApiError, definitelyNotSaved, errorMessage, isOffline } from './errors';

const err = (code: string, status: number) => new ApiError(code, 'm', status);

describe('definitelyNotSaved', () => {
  it('definitelyNotSaved(OFFLINE, false) = true; definitelyNotSaved(OFFLINE, true) = false', () => {
    const offline = err('OFFLINE', 0);
    expect(definitelyNotSaved(offline, false)).toBe(true);
    // Lần gửi trước còn chưa rõ kết quả: tab vẫn khoá (B6).
    expect(definitelyNotSaved(offline, true)).toBe(false);
  });

  it('503 SERVER_SHUTTING_DOWN: máy chính từ chối trước khi chạm DB', () => {
    const down = err('SERVER_SHUTTING_DOWN', 503);
    expect(definitelyNotSaved(down, false)).toBe(true);
    expect(definitelyNotSaved(down, true)).toBe(false);
    // 5xx khác vẫn là chưa rõ.
    expect(definitelyNotSaved(err('INTERNAL', 500), false)).toBe(false);
  });

  it('giữ luật cũ: 4xx chắc chắn chưa ghi, trừ 401/403 khi lần trước chưa rõ; lỗi mạng chưa rõ', () => {
    expect(definitelyNotSaved(err('VALIDATION_FAILED', 400), true)).toBe(true);
    expect(definitelyNotSaved(err('UNAUTHENTICATED', 401), false)).toBe(true);
    expect(definitelyNotSaved(err('UNAUTHENTICATED', 401), true)).toBe(false);
    expect(definitelyNotSaved(err('PERMISSION_DENIED', 403), true)).toBe(false);
    expect(definitelyNotSaved(err('NETWORK_ERROR', 0), false)).toBe(false);
    expect(definitelyNotSaved(new Error('x'), false)).toBe(false);
  });
});

describe('isOffline / errorMessage', () => {
  it('nhận biết OFFLINE và hiện thông báo tiếng Việt', () => {
    expect(isOffline(err('OFFLINE', 0))).toBe(true);
    expect(isOffline(err('NETWORK_ERROR', 0))).toBe(false);
    expect(isOffline('OFFLINE')).toBe(false);
    expect(errorMessage(new ApiError('OFFLINE', '', 0))).toMatch(/kết nối/);
    expect(errorMessage(new ApiError('SERVER_SHUTTING_DOWN', '', 503))).toMatch(/đang tắt/);
    expect(errorMessage(new ApiError('DEVICE_REVOKED', '', 401))).toMatch(/thu hồi/);
  });
});
