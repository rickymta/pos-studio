// Kiểm một địa chỉ có đúng là máy chính đang giữ token của thiết bị này không (V20, công thức P2
// như `pos_api::proof::verify_server`): máy chính chứng minh nó biết token mà thiết bị không gửi
// token đi. `store_id` là công khai nên máy nào trong LAN cũng giả được "cùng cửa hàng"; chỉ máy
// chính thật (hoặc máy dự phòng đã nâng, có bản sao `token_hash`) mới trả đúng bằng chứng.
import { createApiClient } from '@/lib/api/client';
import type { components } from '@/lib/api/schema';

type ProofResponse = components['schemas']['DeviceProofResponse'];

const PROOF_PREFIX = 'pos-studio/device-proof/v1';

function hex(bytes: ArrayBuffer | Uint8Array): string {
  return Array.from(new Uint8Array(bytes), (b) => b.toString(16).padStart(2, '0')).join('');
}

/** SHA-256 hex của chuỗi UTF-8. */
export async function sha256Hex(text: string): Promise<string> {
  return hex(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text)));
}

/** HMAC-SHA256 hex. */
async function hmacHex(key: string, msg: string): Promise<string> {
  const enc = new TextEncoder();
  const k = await crypto.subtle.importKey(
    'raw',
    enc.encode(key),
    { name: 'HMAC', hash: 'SHA-256' },
    false,
    ['sign'],
  );
  return hex(await crypto.subtle.sign('HMAC', k, enc.encode(msg)));
}

/**
 * Bằng chứng máy chính phải trả: HMAC-SHA256 hex, khoá = SHA-256 hex của token, trên
 * `"pos-studio/device-proof/v1\n{device_id}\n{nonce}\n{host}"`.
 */
export async function deviceProof(
  deviceToken: string,
  deviceId: string,
  nonce: string,
  host: string,
): Promise<string> {
  const key = await sha256Hex(deviceToken);
  return hmacHex(key, `${PROOF_PREFIX}\n${deviceId}\n${nonce}\n${host}`);
}

/** So hai chuỗi trong thời gian không phụ thuộc vị trí ký tự khác đầu tiên. */
export function constantTimeEqual(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

/** Nonce ngẫu nhiên 32 byte, hex (64 ký tự, hợp luật `[A-Za-z0-9_-]{16,128}` của máy chính). */
export function newNonce(): string {
  return hex(crypto.getRandomValues(new Uint8Array(32)));
}

/**
 * Hỏi máy ở `url` (`http(s)://host[:port]`) chứng minh nó biết token `deviceToken` của
 * `deviceId`. `true` khi bằng chứng khớp; bằng chứng sai, phản hồi hỏng hay không gọi được →
 * `false`. `Host` mà máy kia thấy là `host:port` của `url` (trình duyệt / WebView tự đặt).
 */
export async function verifyServer(
  url: string,
  deviceId: string,
  deviceToken: string,
): Promise<boolean> {
  let host: string;
  try {
    host = new URL(url).host;
  } catch {
    return false;
  }
  const nonce = newNonce();
  const client = createApiClient({
    baseUrl: url,
    getTokens: () => ({}),
    onUnauthenticated: () => {},
    onVersionMismatch: () => {},
  });
  let proof: unknown;
  try {
    const r = await client.post<ProofResponse>('/api/v1/devices/prove', {
      device_id: deviceId,
      nonce,
    });
    proof = r?.proof;
  } catch {
    return false;
  }
  if (typeof proof !== 'string') return false;
  const expected = await deviceProof(deviceToken, deviceId, nonce, host);
  return constantTimeEqual(proof, expected);
}
