import { canPickFiles, saveFile } from '@/lib/native';
import { vi } from '@/locales/vi';
import { ApiError } from './errors';

export const API_VERSION = '1';

/** Bản ứng dụng (từ `package.json`, vite thay lúc build), gửi kèm mọi request và `hello` WS. */
export const APP_VERSION: string = import.meta.env.VITE_APP_VERSION || 'dev';

const DEV_API_VERSION_KEY = 'pos.devApiVersion';

/**
 * Phiên bản API client gửi đi. Khi dev được ghi đè bằng `localStorage['pos.devApiVersion']` để
 * thử màn "không tương thích" (N13); bản build luôn là [`API_VERSION`].
 */
export function apiVersion(): string {
  if (import.meta.env.DEV) {
    try {
      const v = localStorage.getItem(DEV_API_VERSION_KEY);
      if (v) return v;
    } catch {
      // localStorage bị chặn: dùng bản mặc định.
    }
  }
  return API_VERSION;
}

/** Máy chính khác phiên bản API: `server` là API của máy chính, `serverApp` là bản ứng dụng. */
export interface VersionMismatch {
  server: string;
  serverApp?: string;
}

export interface ApiClientOptions {
  baseUrl: string;
  getTokens: () => { device?: string; session?: string };
  onUnauthenticated: () => void;
  onVersionMismatch: (info: VersionMismatch) => void;
  /** 401 `DEVICE_REVOKED`: thiết bị bị thu hồi, phải xoá token và ghép nối lại. */
  onDeviceRevoked?: () => void;
  /** 401 `DEVICE_UNKNOWN`: máy chính không nhận ra token thiết bị (ghép lại sang máy khác…). */
  onDeviceUnknown?: () => void;
  /** `true` khi mất kết nối: request ghi bị từ chối bằng `OFFLINE` **trước khi gửi** (N10). */
  isWriteLocked?: () => boolean;
  /** 503 `SERVER_MAINTENANCE`: máy chính đang khôi phục dữ liệu — khoá ghi như mất kết nối (M7). */
  onMaintenance?: () => void;
}

const WRITE_METHODS = new Set(['POST', 'PUT', 'PATCH', 'DELETE']);
/**
 * Không bị khoá ghi khi mất kết nối: đăng nhập / đăng xuất không ghi dữ liệu nghiệp vụ, và người
 * dùng phải đăng xuất được (đổi ca, rời quầy) kể cả khi kênh sự kiện đang rớt.
 */
const WRITE_LOCK_EXEMPT = new Set(['/api/v1/auth/login', '/api/v1/auth/logout']);

type Query = Record<string, string | number | boolean | undefined | null>;

export interface ApiClient {
  get<T>(path: string, query?: Query): Promise<T>;
  post<T>(path: string, body?: unknown): Promise<T>;
  put<T>(path: string, body?: unknown): Promise<T>;
  patch<T>(path: string, body?: unknown): Promise<T>;
  del<T>(path: string): Promise<T>;
  /** multipart `file`; mặc định `POST` (logo cửa hàng dùng `PUT`). */
  upload<T>(path: string, file: File, method?: 'POST' | 'PUT'): Promise<T>;
  /** `GET` lấy file (vd. xlsx) dạng Blob; header và lỗi như mọi request khác. */
  download(path: string, query?: Query): Promise<Blob>;
  /** Như `download`, kèm tên file từ `Content-Disposition` (`null` khi không đọc được). */
  downloadFile(path: string, query?: Query): Promise<DownloadedFile>;
}

export interface DownloadedFile {
  blob: Blob;
  filename: string | null;
}

/** Tên file trong `Content-Disposition` (`filename*=UTF-8''…` hoặc `filename="…"`). */
export function filenameFromDisposition(header: string | null): string | null {
  if (!header) return null;
  const star = /filename\*\s*=\s*UTF-8''([^;]+)/i.exec(header);
  if (star) {
    try {
      return decodeURIComponent(star[1]!.trim());
    } catch {
      // Mã hoá hỏng: thử dạng `filename=`.
    }
  }
  const plain = /filename\s*=\s*(?:"([^"]*)"|([^;]+))/i.exec(header);
  const name = (plain?.[1] ?? plain?.[2] ?? '').trim();
  return name || null;
}

/**
 * Lưu file tải về (V16): ứng dụng desktop mở hộp thoại lưu của vỏ (`native.saveFile`, không phụ
 * thuộc `<a download>` của WebView2); trình duyệt dùng `<a download>`. `false` khi người dùng huỷ
 * hộp thoại lưu.
 */
export async function saveDownload(blob: Blob, filename: string): Promise<boolean> {
  if (!canPickFiles()) {
    saveBlob(blob, filename);
    return true;
  }
  // jsdom / WebView cũ có thể thiếu `Blob.arrayBuffer`.
  const buf =
    typeof blob.arrayBuffer === 'function'
      ? await blob.arrayBuffer()
      : await new Response(blob).arrayBuffer();
  const saved = await saveFile(new Uint8Array(buf), filename);
  return saved !== null;
}

/** Lưu Blob thành file qua thẻ `<a download>` tạm thời (trình duyệt). */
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

/** Đọc `details` của `API_VERSION_MISMATCH` (HTTP 409 hoặc tin `error` trên WS). */
export function versionMismatch(details: unknown): VersionMismatch {
  const d = details as { server?: unknown; server_app_version?: unknown } | undefined;
  const out: VersionMismatch = { server: typeof d?.server === 'string' ? d.server : '?' };
  if (typeof d?.server_app_version === 'string') out.serverApp = d.server_app_version;
  return out;
}

export function createApiClient(opts: ApiClientOptions): ApiClient {
  async function request<T>(
    method: string,
    path: string,
    init: { query?: Query; body?: unknown; file?: File; blob?: 'blob' | 'named' } = {},
  ): Promise<T> {
    // Chắc chắn chưa gửi gì, nên lỗi này là "chưa ghi" (xem `definitelyNotSaved`).
    if (WRITE_METHODS.has(method) && !WRITE_LOCK_EXEMPT.has(path) && opts.isWriteLocked?.()) {
      throw new ApiError('OFFLINE', vi.error.OFFLINE, 0);
    }
    const headers = new Headers({
      'X-Pos-Api-Version': apiVersion(),
      'X-Pos-App-Version': APP_VERSION,
    });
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
      if (res.status === 401 && code === 'DEVICE_REVOKED') opts.onDeviceRevoked?.();
      if (res.status === 401 && code === 'DEVICE_UNKNOWN') opts.onDeviceUnknown?.();
      if (res.status === 503 && code === 'SERVER_MAINTENANCE') opts.onMaintenance?.();
      if (res.status === 409 && code === 'API_VERSION_MISMATCH') {
        opts.onVersionMismatch(versionMismatch(parsed?.details));
      }
      throw err;
    }

    if (init.blob === 'blob') return (await res.blob()) as T;
    if (init.blob === 'named') {
      const file: DownloadedFile = {
        blob: await res.blob(),
        filename: filenameFromDisposition(res.headers.get('Content-Disposition')),
      };
      return file as T;
    }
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
    upload: (path, file, method = 'POST') => request(method, path, { file }),
    download: (path, query) => request<Blob>('GET', path, { query, blob: 'blob' }),
    downloadFile: (path, query) => request<DownloadedFile>('GET', path, { query, blob: 'named' }),
  };
}
