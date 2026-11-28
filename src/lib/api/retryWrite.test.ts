import { ApiError } from './errors';
import { sendWithRetry } from './retryWrite';

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const net = () => new ApiError('NETWORK_ERROR', 'mạng', 0);

describe('sendWithRetry', () => {
  it('sendWithRetry: NETWORK_ERROR hai lần rồi thành công → 3 lần gọi, cùng requestId', async () => {
    const sleep = vi.fn(() => Promise.resolve());
    const run = vi
      .fn<(id: string) => Promise<string>>()
      .mockRejectedValueOnce(net())
      .mockRejectedValueOnce(net())
      .mockResolvedValueOnce('ok');
    await expect(sendWithRetry(run, { sleep })).resolves.toBe('ok');
    expect(run).toHaveBeenCalledTimes(3);
    const ids = run.mock.calls.map((c) => c[0]);
    expect(ids[0]).toMatch(UUID);
    expect(new Set(ids).size).toBe(1);
    // Mặc định chờ 1 s rồi 3 s.
    expect(sleep.mock.calls).toEqual([[1000], [3000]]);
  });

  it('sendWithRetry: hết lượt → WRITE_UNCERTAIN; OFFLINE và 400 không thử lại', async () => {
    const sleep = vi.fn(() => Promise.resolve());
    const always = vi.fn<(id: string) => Promise<void>>().mockRejectedValue(net());
    const err = await sendWithRetry(always, { sleep }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err).toMatchObject({ code: 'WRITE_UNCERTAIN', status: 0 });
    expect((err as ApiError).message).toMatch(/chưa rõ đã lưu chưa/);
    expect(always).toHaveBeenCalledTimes(3);

    for (const e of [
      new ApiError('OFFLINE', 'mất kết nối', 0),
      new ApiError('VALIDATION_FAILED', 'sai', 400, { field: 'request_id', reason: 'x' }),
      new ApiError('HTTP_500', 'lỗi', 500),
    ]) {
      const once = vi.fn<(id: string) => Promise<void>>().mockRejectedValue(e);
      await expect(sendWithRetry(once, { sleep, delays: [0, 0] })).rejects.toBe(e);
      expect(once).toHaveBeenCalledTimes(1);
    }
    // Mỗi lần gọi sendWithRetry là một request_id mới.
    const echo = vi.fn<(id: string) => Promise<string>>((id) => Promise.resolve(id));
    expect(await sendWithRetry(echo)).not.toBe(await sendWithRetry(echo));
  });

  it('đã có NETWORK_ERROR thì lỗi sau (OFFLINE, 401, 503, 4xx) đều là WRITE_UNCERTAIN, không gửi thêm', async () => {
    const sleep = vi.fn(() => Promise.resolve());
    for (const later of [
      new ApiError('OFFLINE', 'mất kết nối', 0),
      new ApiError('UNAUTHORIZED', 'hết phiên', 401),
      new ApiError('SERVER_SHUTTING_DOWN', 'đang tắt', 503),
      new ApiError('VALIDATION_FAILED', 'sai', 400, {
        field: 'status',
        reason: 'phiếu kiểm kho không còn ở trạng thái đang đếm',
      }),
      new Error('lạ'),
    ]) {
      const run = vi
        .fn<(id: string) => Promise<void>>()
        .mockRejectedValueOnce(net())
        .mockRejectedValueOnce(later);
      const err = await sendWithRetry(run, { sleep }).catch((e: unknown) => e);
      expect(err).toMatchObject({ code: 'WRITE_UNCERTAIN', status: 0 });
      expect((err as ApiError).details).toEqual({ cause: later });
      expect(run).toHaveBeenCalledTimes(2);
    }
  });
});
