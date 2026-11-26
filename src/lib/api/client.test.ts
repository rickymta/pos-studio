import { createApiClient, saveBlob } from './client';
import { ApiError } from './errors';

function jsonResponse(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function setup(fetchImpl: typeof fetch) {
  vi.stubGlobal('fetch', fetchImpl);
  const onUnauthenticated = vi.fn();
  const onVersionMismatch = vi.fn();
  const client = createApiClient({
    baseUrl: 'http://x',
    getTokens: () => ({ device: 'd1', session: 's1' }),
    onUnauthenticated,
    onVersionMismatch,
  });
  return { client, onUnauthenticated, onVersionMismatch };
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

  it("409 API_VERSION_MISMATCH gọi onVersionMismatch('2')", async () => {
    const f = vi.fn().mockResolvedValue(
      jsonResponse(409, {
        code: 'API_VERSION_MISMATCH',
        message: 'Sai phiên bản',
        details: { server: '2' },
      }),
    );
    const { client, onVersionMismatch } = setup(f);
    await expect(client.get('/x')).rejects.toBeInstanceOf(ApiError);
    expect(onVersionMismatch).toHaveBeenCalledWith('2');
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
});
