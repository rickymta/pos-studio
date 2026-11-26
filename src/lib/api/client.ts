import { vi } from '@/locales/vi';
import { ApiError } from './errors';

export const API_VERSION = '1';

export interface ApiClientOptions {
  baseUrl: string;
  getTokens: () => { device?: string; session?: string };
  onUnauthenticated: () => void;
  onVersionMismatch: (server: string) => void;
}

type Query = Record<string, string | number | boolean | undefined | null>;

export interface ApiClient {
  get<T>(path: string, query?: Query): Promise<T>;
  post<T>(path: string, body?: unknown): Promise<T>;
  put<T>(path: string, body?: unknown): Promise<T>;
  patch<T>(path: string, body?: unknown): Promise<T>;
  del<T>(path: string): Promise<T>;
  upload<T>(path: string, file: File): Promise<T>;
  /** `GET` lấy file (vd. xlsx) dạng Blob; header và lỗi như mọi request khác. */
  download(path: string, query?: Query): Promise<Blob>;
}

/** Lưu Blob thành file qua thẻ `<a download>` tạm thời. */
export function saveBlob(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.style.display = 'none';
  document.body.appendChild(a);
  try {
    a.click();
  } finally {
    a.remove();
    // Thu hồi sau một nhịp để trình duyệt kịp bắt đầu tải.
    setTimeout(() => URL.revokeObjectURL(url), 0);
  }
}

function buildUrl(baseUrl: string, path: string, query?: Query): string {
  const url = baseUrl.replace(/\/+$/, '') + path;
  if (!query) return url;
  const qs = new URLSearchParams();
  for (const [k, v] of Object.entries(query)) {
    if (v !== undefined && v !== null && v !== '') qs.set(k, String(v));
  }
  const s = qs.toString();
  return s ? `${url}?${s}` : url;
}

export function createApiClient(opts: ApiClientOptions): ApiClient {
  async function request<T>(
    method: string,
    path: string,
    init: { query?: Query; body?: unknown; file?: File; blob?: boolean } = {},
  ): Promise<T> {
    const headers = new Headers({ 'X-Pos-Api-Version': API_VERSION });
    const { device, session } = opts.getTokens();
    if (device) headers.set('X-Device-Token', device);
    if (session) headers.set('Authorization', `Bearer ${session}`);

    let body: BodyInit | undefined;
    if (init.file) {
      // multipart/form-data với trường `file`; để trình duyệt tự đặt Content-Type (kèm boundary).
      const form = new FormData();
      form.append('file', init.file);
      body = form;
    } else if (init.body !== undefined) {
      headers.set('Content-Type', 'application/json');
      body = JSON.stringify(init.body);
    }

    let res: Response;
    try {
      res = await fetch(buildUrl(opts.baseUrl, path, init.query), { method, headers, body });
    } catch {
      throw new ApiError('NETWORK_ERROR', vi.error.NETWORK_ERROR, 0);
    }

    if (!res.ok) {
      let parsed: { code?: unknown; message?: unknown; details?: unknown } | undefined;
      try {
        parsed = (await res.json()) as typeof parsed;
      } catch {
        parsed = undefined;
      }
      const code = typeof parsed?.code === 'string' ? parsed.code : `HTTP_${res.status}`;
      const message =
        (typeof parsed?.message === 'string' && parsed.message) ||
        res.statusText ||
        vi.error.unknown;
      const err = new ApiError(code, message, res.status, parsed?.details);
      if (res.status === 401 && code === 'UNAUTHENTICATED') opts.onUnauthenticated();
      if (res.status === 409 && code === 'API_VERSION_MISMATCH') {
        const server = (parsed?.details as { server?: unknown } | undefined)?.server;
        opts.onVersionMismatch(typeof server === 'string' ? server : '?');
      }
      throw err;
    }

    if (init.blob) return (await res.blob()) as T;
    if (res.status === 204) return undefined as T;
    const text = await res.text();
    return (text ? JSON.parse(text) : undefined) as T;
  }

  return {
    get: (path, query) => request('GET', path, { query }),
    post: (path, body) => request('POST', path, { body }),
    put: (path, body) => request('PUT', path, { body }),
    patch: (path, body) => request('PATCH', path, { body }),
    del: (path) => request('DELETE', path),
    upload: (path, file) => request('POST', path, { file }),
    download: (path, query) => request<Blob>('GET', path, { query, blob: true }),
  };
}
