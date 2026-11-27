/** Cổng mặc định của máy chính (`ServerConfig` / `device-config.json`). */
export const DEFAULT_PORT = 47615;

/**
 * Luật như `validate_server_url` của vỏ: `http(s)://host[:port]` (IPv6 trong `[]`), không đường
 * dẫn, query, userinfo hay khoảng trắng; bỏ `/` cuối.
 */
function validServerUrl(raw: string): string | null {
  const url = raw.trim().replace(/\/+$/, '');
  const m = /^https?:\/\/(.*)$/i.exec(url);
  const rest = m?.[1] ?? '';
  if (!m || rest === '' || /[\s/?#@]/.test(rest)) return null;
  let host: string;
  let port: string | undefined;
  if (rest.startsWith('[')) {
    const close = rest.indexOf(']');
    if (close < 0) return null;
    host = rest.slice(1, close);
    const after = rest.slice(close + 1);
    if (after !== '') {
      if (!after.startsWith(':')) return null;
      port = after.slice(1);
    }
  } else {
    const i = rest.indexOf(':');
    host = i < 0 ? rest : rest.slice(0, i);
    port = i < 0 ? undefined : rest.slice(i + 1);
  }
  const hostOk = host !== '' && /^[A-Za-z0-9.\-_:]+$/.test(host);
  const portOk =
    port === undefined || (/^\d{1,5}$/.test(port) && Number(port) > 0 && Number(port) <= 65535);
  return hostOk && portOk ? url : null;
}

/**
 * Địa chỉ người dùng gõ → URL máy chính: `"192.168.1.10"` → `"http://192.168.1.10:47615"`,
 * `"192.168.1.10:5000"` → `"http://192.168.1.10:5000"`; có sẵn `http(s)://` thì giữ nguyên.
 * Sai luật → `null`.
 */
export function normalizeServerInput(s: string): string | null {
  const raw = s.trim().replace(/\/+$/, '');
  if (raw === '') return null;
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(raw)) return validServerUrl(raw);
  // Không có scheme: thiếu cổng thì thêm cổng mặc định (IPv6 phải nằm trong `[]`).
  const hasPort = raw.startsWith('[') ? /\]:[^\]]*$/.test(raw) : raw.includes(':');
  return validServerUrl(`http://${raw}${hasPort ? '' : `:${DEFAULT_PORT}`}`);
}

export type ApiCompat = 'ok' | 'update-this' | 'update-main';

/**
 * So phiên bản API (số nguyên): client cũ hơn → cập nhật thiết bị này; client mới hơn → cập nhật
 * máy chính trước (spec 5.4). Không phải số mà khác nhau → coi như thiết bị này phải cập nhật.
 */
export function compareApi(client: string, server: string): ApiCompat {
  if (client === server) return 'ok';
  const c = Number.parseInt(client, 10);
  const s = Number.parseInt(server, 10);
  if (Number.isNaN(c) || Number.isNaN(s)) return 'update-this';
  if (c === s) return 'ok';
  return c < s ? 'update-this' : 'update-main';
}

/** `"482913"` → `"482 913"` (dùng cho mọi độ dài ≤ 6). */
export function formatCode(code: string): string {
  return code.length > 3 ? `${code.slice(0, 3)} ${code.slice(3)}` : code;
}

/** Chỉ giữ chữ số, tối đa 6 (dán được `"482 913"`). */
export function cleanCode(s: string): string {
  return s.replace(/\D/g, '').slice(0, 6);
}
