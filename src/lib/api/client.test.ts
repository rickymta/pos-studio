import { isWriteLocked, useConnection } from '@/stores/connection';
import { createApiClient, filenameFromDisposition, saveBlob, saveDownload } from './client';
import { ApiError } from './errors';

const native = vi.hoisted(() => ({
  canPickFiles: vi.fn(() => false),
  saveFile: vi.fn<(bytes: Uint8Array, name: string) => Promise<string | null>>(() =>
    Promise.resolve('C:/x.xlsx'),
  ),
}));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

function jsonResponse(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function setup(
  fetchImpl: typeof fetch,
  opts: { locked?: () => boolean; onMaintenance?: () => void } = {},
) {
  vi.stubGlobal('fetch', fetchImpl);
  const onUnauthenticated = vi.fn();
  const onVersionMismatch = vi.fn();
  const onDeviceRevoked = vi.fn();
  const onDeviceUnknown = vi.fn();
  const client = createApiClient({
    baseUrl: 'http://x',
    getTokens: () => ({ device: 'd1', session: 's1' }),
    onUnauthenticated,
    onVersionMismatch,
    onDeviceRevoked,
    onDeviceUnknown,
    isWriteLocked: opts.locked,
    onMaintenance: opts.onMaintenance,
  });
  return { client, onUnauthenticated, onVersionMismatch, onDeviceRevoked, onDeviceUnknown };
}

afterEach(() => vi.unstubAllGlobals());

describe('api client', () => {
  it('gửi header phiên bản và token', async () => {
    const f = vi.fn().mockResolvedValue(jsonResponse(200, { ok: true }));
    const { client } = setup(f);
    await client.get('/api/v1/auth/me', { q: 'a b' });
    const [url, init] = f.mock.calls[0] as [string, RequestInit];
    expect(url).toBe('http://x/api/v1/auth/me?q=a+b');
    const h = new Headers(init.headers);
    expect(h.get('X-Pos-Api-Version')).toBe('1');
    expect(h.get('X-Device-Token')).toBe('d1');
    expect(h.get('Authorization')).toBe('Bearer s1');
  });

  it('401 UNAUTHENTICATED gọi onUnauthenticated và ném ApiError', async () => {
    const f = vi
      .fn()
      .mockResolvedValue(jsonResponse(401, { code: 'UNAUTHENTICATED', message: 'Chưa đăng nhập' }));
    const { client, onUnauthenticated } = setup(f);
    const err = await client.get('/x').catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).code).toBe('UNAUTHENTICATED');
    expect((err as ApiError).status).toBe(401);
    expect(onUnauthenticated).toHaveBeenCalledOnce();
  });

  it("409 API_VERSION_MISMATCH không có server_app_version gọi onVersionMismatch({server: '2'})", async () => {
    const f = vi.fn().mockResolvedValue(
      jsonResponse(409, {
        code: 'API_VERSION_MISMATCH',
        message: 'Sai phiên bản',
        details: { server: '2' },
      }),
    );
    const { client, onVersionMismatch } = setup(f);
    await expect(client.get('/x')).rejects.toBeInstanceOf(ApiError);
    expect(onVersionMismatch).toHaveBeenCalledWith({ server: '2' });
  });

  it('client: 401 DEVICE_REVOKED gọi onDeviceRevoked; 409 mismatch gọi onVersionMismatch với server_app_version', async () => {
    const f = vi
      .fn()
      .mockResolvedValueOnce(
        jsonResponse(401, { code: 'DEVICE_REVOKED', message: 'Thiết bị đã bị thu hồi' }),
      )
      .mockResolvedValueOnce(
        jsonResponse(409, {
          code: 'API_VERSION_MISMATCH',
          message: 'Sai phiên bản',
          details: { server: '2', server_app_version: '0.2.0' },
        }),
      );
    const { client, onDeviceRevoked, onUnauthenticated, onVersionMismatch } = setup(f);
    const err = await client.get('/x').catch((e: unknown) => e);
    expect((err as ApiError).code).toBe('DEVICE_REVOKED');
    expect(onDeviceRevoked).toHaveBeenCalledOnce();
    expect(onUnauthenticated).not.toHaveBeenCalled();
    await expect(client.get('/x')).rejects.toBeInstanceOf(ApiError);
    expect(onVersionMismatch).toHaveBeenCalledWith({ server: '2', serverApp: '0.2.0' });
  });

  it('client: offline thì POST ném OFFLINE và fetch không được gọi; GET vẫn gửi', async () => {
    const f = vi.fn().mockImplementation(() => Promise.resolve(jsonResponse(200, { ok: true })));
    let locked = true;
    const { client } = setup(f, { locked: () => locked });
    for (const call of [
      () => client.post('/x', { a: 1 }),
      () => client.put('/x', { a: 1 }),
      () => client.patch('/x', { a: 1 }),
      () => client.del('/x'),
      () => client.upload('/x', new File(['x'], 'a.png')),
    ]) {
      const err = await call().catch((e: unknown) => e);
      expect(err).toBeInstanceOf(ApiError);
      expect((err as ApiError).code).toBe('OFFLINE');
      expect((err as ApiError).status).toBe(0);
    }
    expect(f).not.toHaveBeenCalled();
    await client.get('/x');
    await client.download('/x');
    expect(f).toHaveBeenCalledTimes(2);
    locked = false;
    await client.post('/x', {});
    expect(f).toHaveBeenCalledTimes(3);
  });

  it('offline vẫn đăng nhập / đăng xuất được (không khoá ghi auth)', async () => {
    const f = vi.fn().mockImplementation(() => Promise.resolve(jsonResponse(200, {})));
    const { client } = setup(f, { locked: () => true });
    await client.post('/api/v1/auth/logout');
    await client.post('/api/v1/auth/login', { username: 'a', password: 'b' });
    expect(f).toHaveBeenCalledTimes(2);
    const err = await client.post('/api/v1/auth/password', {}).catch((e: unknown) => e);
    expect((err as ApiError).code).toBe('OFFLINE');
    expect(f).toHaveBeenCalledTimes(2);
  });

  it('401 DEVICE_UNKNOWN → onDeviceUnknown (không phải onUnauthenticated)', async () => {
    const f = vi
      .fn()
      .mockResolvedValue(jsonResponse(401, { code: 'DEVICE_UNKNOWN', message: 'Không nhận ra' }));
    const { client, onDeviceUnknown, onUnauthenticated } = setup(f);
    await expect(client.post('/api/v1/auth/login', {})).rejects.toMatchObject({
      code: 'DEVICE_UNKNOWN',
      status: 401,
    });
    expect(onDeviceUnknown).toHaveBeenCalledOnce();
    expect(onUnauthenticated).not.toHaveBeenCalled();
  });

  it('gửi X-Pos-App-Version; dev ghi đè API version bằng pos.devApiVersion', async () => {
    const f = vi.fn().mockImplementation(() => Promise.resolve(jsonResponse(200, {})));
    const { client } = setup(f);
    await client.get('/x');
    let h = new Headers((f.mock.calls[0] as [string, RequestInit])[1].headers);
    expect(h.get('X-Pos-App-Version')).toBe('0.1.0');
    expect(h.get('X-Pos-Api-Version')).toBe('1');
    localStorage.setItem('pos.devApiVersion', '2');
    await client.get('/x');
    h = new Headers((f.mock.calls[1] as [string, RequestInit])[1].headers);
    expect(h.get('X-Pos-Api-Version')).toBe('2');
  });

  it('lỗi mạng ném ApiError code NETWORK_ERROR', async () => {
    const f = vi.fn().mockRejectedValue(new TypeError('Failed to fetch'));
    const { client } = setup(f);
    const err = await client.get('/x').catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).code).toBe('NETWORK_ERROR');
  });

  it('body lỗi không phải JSON → HTTP_<status>', async () => {
    const f = vi.fn().mockResolvedValue(new Response('boom', { status: 502 }));
    const { client } = setup(f);
    const err = await client.get('/x').catch((e: unknown) => e);
    expect((err as ApiError).code).toBe('HTTP_502');
  });

  it('lỗi JSON không có message và statusText rỗng → message mặc định', async () => {
    const f = vi
      .fn()
      .mockResolvedValue(
        new Response(JSON.stringify({ code: 'X' }), { status: 500, statusText: '' }),
      );
    const { client } = setup(f);
    const err = await client.get('/x').catch((e: unknown) => e);
    expect((err as ApiError).code).toBe('X');
    expect((err as ApiError).message).toBe('Đã có lỗi xảy ra');
  });

  it('post gửi JSON; 204 trả undefined', async () => {
    const f = vi.fn().mockResolvedValue(new Response(null, { status: 204 }));
    const { client } = setup(f);
    const out = await client.post('/x', { a: 1 });
    expect(out).toBeUndefined();
    const [, init] = f.mock.calls[0] as [string, RequestInit];
    expect(init.method).toBe('POST');
    expect(init.body).toBe('{"a":1}');
    expect(new Headers(init.headers).get('Content-Type')).toBe('application/json');
  });
});

describe('api client upload', () => {
  it('gửi multipart với trường file, không tự đặt Content-Type', async () => {
    const f = vi.fn().mockResolvedValue(jsonResponse(201, { id: 'i1' }));
    const { client } = setup(f);
    await client.upload(
      '/api/v1/products/p/images',
      new File(['x'], 'a.png', { type: 'image/png' }),
    );
    const [, init] = f.mock.calls[0] as [string, RequestInit];
    expect(init.body).toBeInstanceOf(FormData);
    expect((init.body as FormData).get('file')).toBeInstanceOf(File);
    expect(new Headers(init.headers).has('Content-Type')).toBe(false);
  });
});

describe('api client download', () => {
  it('client.download gửi header phiên bản/token và trả Blob', async () => {
    const f = vi.fn().mockResolvedValue(
      new Response(new Uint8Array([80, 75, 3, 4]), {
        status: 200,
        headers: { 'Content-Type': 'application/vnd.ms-excel' },
      }),
    );
    const { client } = setup(f);
    const blob = await client.download('/api/v1/exports/products.xlsx');
    const [url, init] = f.mock.calls[0] as [string, RequestInit];
    expect(url).toBe('http://x/api/v1/exports/products.xlsx');
    expect(init.method).toBe('GET');
    const h = new Headers(init.headers);
    expect(h.get('X-Pos-Api-Version')).toBe('1');
    expect(h.get('X-Device-Token')).toBe('d1');
    expect(h.get('Authorization')).toBe('Bearer s1');
    expect(blob).toBeInstanceOf(Blob);
    expect(blob.size).toBe(4);
  });

  it('client.download lỗi trả ApiError như mọi request', async () => {
    const f = vi
      .fn()
      .mockResolvedValue(
        jsonResponse(403, { code: 'PERMISSION_DENIED', message: 'Không có quyền' }),
      );
    const { client } = setup(f);
    const err = await client.download('/x').catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).code).toBe('PERMISSION_DENIED');
  });

  it('503 SERVER_MAINTENANCE: khoá ghi như mất kết nối', async () => {
    useConnection.setState(useConnection.getInitialState(), true);
    useConnection.getState().setStatus('online');
    const f = vi
      .fn()
      .mockResolvedValue(
        jsonResponse(503, { code: 'SERVER_MAINTENANCE', message: 'Đang khôi phục' }),
      );
    const onMaintenance = vi.fn(() => useConnection.getState().noteMaintenance());
    const { client } = setup(f, { locked: isWriteLocked, onMaintenance });
    vi.useFakeTimers();
    try {
      const err = await client.get('/api/v1/products').catch((e: unknown) => e);
      expect((err as ApiError).code).toBe('SERVER_MAINTENANCE');
      expect(onMaintenance).toHaveBeenCalledOnce();
      expect(isWriteLocked()).toBe(true);
      // Ghi bị chặn trước khi gửi (như mất kết nối).
      const write = await client.post('/api/v1/sales/checkout', {}).catch((e: unknown) => e);
      expect((write as ApiError).code).toBe('OFFLINE');
      expect(f).toHaveBeenCalledTimes(1);
      // Kênh sự kiện nối lại (máy chính xong khôi phục) → mở khoá.
      useConnection.getState().setStatus('online');
      expect(isWriteLocked()).toBe(false);
      // Hoặc tự hết sau một lúc.
      useConnection.getState().noteMaintenance();
      expect(isWriteLocked()).toBe(true);
      vi.advanceTimersByTime(15_000);
      expect(isWriteLocked()).toBe(false);
      // 503 khác (máy chính tắt) không phải bảo trì.
      f.mockResolvedValue(jsonResponse(503, { code: 'SERVER_SHUTTING_DOWN', message: 'Tắt' }));
      await client.get('/api/v1/products').catch(() => {});
      expect(onMaintenance).toHaveBeenCalledOnce();
    } finally {
      vi.useRealTimers();
    }
  });

  it('downloadFile trên desktop gọi saveFile với byte và tên file; trình duyệt dùng <a download>', async () => {
    native.canPickFiles.mockReturnValue(true);
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    try {
      expect(await saveDownload(new Blob(['abc']), 'báo cáo.xlsx')).toBe(true);
      expect(native.saveFile).toHaveBeenCalledOnce();
      const [bytes, name] = native.saveFile.mock.calls[0]!;
      expect(Array.from(bytes)).toEqual([97, 98, 99]);
      expect(name).toBe('báo cáo.xlsx');
      expect(click).not.toHaveBeenCalled();
      // Huỷ hộp thoại lưu.
      native.saveFile.mockResolvedValueOnce(null);
      expect(await saveDownload(new Blob(['x']), 'a.xlsx')).toBe(false);

      native.canPickFiles.mockReturnValue(false);
      native.saveFile.mockClear();
      const orig = { create: URL.createObjectURL, revoke: URL.revokeObjectURL };
      URL.createObjectURL = vi.fn(() => 'blob:x');
      URL.revokeObjectURL = vi.fn();
      try {
        expect(await saveDownload(new Blob(['x']), 'a.xlsx')).toBe(true);
      } finally {
        URL.createObjectURL = orig.create;
        URL.revokeObjectURL = orig.revoke;
      }
      expect(click).toHaveBeenCalledOnce();
      expect(native.saveFile).not.toHaveBeenCalled();
    } finally {
      click.mockRestore();
      native.canPickFiles.mockReturnValue(false);
    }
  });

  it('saveBlob lưu file qua thẻ <a download> rồi dọn dẹp', () => {
    // jsdom không có createObjectURL / revokeObjectURL.
    const orig = { create: URL.createObjectURL, revoke: URL.revokeObjectURL };
    const create = vi.fn(() => 'blob:x');
    const revoke = vi.fn();
    URL.createObjectURL = create;
    URL.revokeObjectURL = revoke;
    const seen: { download: string; href: string; attached: boolean }[] = [];
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
      this: HTMLAnchorElement,
    ) {
      seen.push({ download: this.download, href: this.href, attached: this.isConnected });
    });
    vi.useFakeTimers();
    saveBlob(new Blob(['x']), 'hang-hoa.xlsx');
    expect(seen).toEqual([{ download: 'hang-hoa.xlsx', href: 'blob:x', attached: true }]);
    expect(document.querySelector('a[download]')).toBeNull();
    expect(create).toHaveBeenCalledOnce();
    // Thu hồi URL sau một nhịp để trình duyệt kịp bắt đầu tải.
    expect(revoke).not.toHaveBeenCalled();
    vi.runAllTimers();
    vi.useRealTimers();
    expect(revoke).toHaveBeenCalledWith('blob:x');
    click.mockRestore();
    URL.createObjectURL = orig.create;
    URL.revokeObjectURL = orig.revoke;
  });
  it('downloadFile đọc tên file trong Content-Disposition; upload theo method', async () => {
    expect(filenameFromDisposition('attachment; filename="doanh-thu_2026-11-01.xlsx"')).toBe(
      'doanh-thu_2026-11-01.xlsx',
    );
    expect(filenameFromDisposition("attachment; filename*=UTF-8''b%C3%A1o-c%C3%A1o.xlsx")).toBe(
      'báo-cáo.xlsx',
    );
    expect(filenameFromDisposition('attachment; filename=a.xlsx')).toBe('a.xlsx');
    expect(filenameFromDisposition(null)).toBeNull();
    expect(filenameFromDisposition('attachment')).toBeNull();

    const f = vi.fn().mockResolvedValue(
      new Response(new Blob(['x']), {
        status: 200,
        headers: { 'Content-Disposition': 'attachment; filename="ca_1.xlsx"' },
      }),
    );
    const { client } = setup(f);
    const file = await client.downloadFile('/api/v1/reports/shifts.xlsx', { from: '2026-11-01' });
    expect(file.filename).toBe('ca_1.xlsx');
    expect(String(f.mock.calls[0]![0])).toBe('http://x/api/v1/reports/shifts.xlsx?from=2026-11-01');

    f.mockResolvedValue(jsonResponse(200, { ok: true }));
    await client.upload('/api/v1/store/logo', new File(['x'], 'logo.png'), 'PUT');
    expect((f.mock.calls[1]![1] as RequestInit).method).toBe('PUT');
  });
});
