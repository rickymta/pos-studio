import fixture from '../../../crates/pos-api/tests/fixtures/device_proof.json';
import { constantTimeEqual, deviceProof, newNonce, verifyServer } from './verifyServer';

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

/** Máy chính giả: trả bằng chứng của `token` cho `Host` = `host` (máy thật dùng `Host` thật). */
function fakeMain(token: string, host: (url: URL) => string) {
  const calls: { url: string; body: { device_id: string; nonce: string } }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input));
      const body = JSON.parse(String(init?.body)) as { device_id: string; nonce: string };
      calls.push({ url: url.href, body });
      return json(200, { proof: await deviceProof(token, body.device_id, body.nonce, host(url)) });
    }),
  );
  return calls;
}

afterEach(() => vi.unstubAllGlobals());

describe('verifyServer', () => {
  it('tính đúng proof theo fixture chung với Rust; proof sai / Host khác → false', async () => {
    expect(await deviceProof(fixture.token, fixture.device_id, fixture.nonce, fixture.host)).toBe(
      fixture.proof,
    );
    expect(
      await deviceProof(fixture.token, fixture.device_id, fixture.nonce, '192.168.1.11:47615'),
    ).not.toBe(fixture.proof);

    // Máy chính thật: cùng token, Host đúng địa chỉ quầy gọi.
    const calls = fakeMain(fixture.token, (u) => u.host);
    expect(await verifyServer('http://192.168.1.10:47615', fixture.device_id, fixture.token)).toBe(
      true,
    );
    expect(calls[0]?.url).toBe('http://192.168.1.10:47615/api/v1/devices/prove');
    // Không gửi token; nonce 64 hex mới mỗi lần.
    expect(JSON.stringify(calls[0]?.body)).not.toContain(fixture.token);
    expect(calls[0]?.body.nonce).toMatch(/^[0-9a-f]{64}$/);

    // Máy giả mạo chuyển tiếp câu hỏi tới máy chính thật (Host là địa chỉ máy thật).
    fakeMain(fixture.token, () => '192.168.1.10:47615');
    expect(await verifyServer('http://192.168.1.66:47615', fixture.device_id, fixture.token)).toBe(
      false,
    );
    // Máy không biết token.
    fakeMain('token-khac', (u) => u.host);
    expect(await verifyServer('http://192.168.1.10:47615', fixture.device_id, fixture.token)).toBe(
      false,
    );
    // Không gọi được / phản hồi hỏng.
    vi.stubGlobal(
      'fetch',
      vi.fn(() => Promise.reject(new TypeError('Failed to fetch'))),
    );
    expect(await verifyServer('http://192.168.1.10:47615', fixture.device_id, fixture.token)).toBe(
      false,
    );
    vi.stubGlobal(
      'fetch',
      vi.fn(() => Promise.resolve(json(200, { nope: 1 }))),
    );
    expect(await verifyServer('http://192.168.1.10:47615', fixture.device_id, fixture.token)).toBe(
      false,
    );
    expect(await verifyServer('khong-phai-url', fixture.device_id, fixture.token)).toBe(false);
  });

  it('constantTimeEqual và newNonce', () => {
    expect(constantTimeEqual('abc', 'abc')).toBe(true);
    expect(constantTimeEqual('abc', 'abd')).toBe(false);
    expect(constantTimeEqual('abc', 'ab')).toBe(false);
    expect(newNonce()).not.toBe(newNonce());
  });
});
