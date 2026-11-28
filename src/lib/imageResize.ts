import { ApiError } from '@/lib/api/errors';
import { vi } from '@/locales/vi';

/** Cạnh dài tối đa của ảnh tải lên từ điện thoại (A11). Máy chính vẫn tự thu về 1024 / 256 px. */
export const MAX_EDGE = 2048;
export const JPEG_QUALITY = 0.85;
/** File lớn hơn mức này thì luôn nén lại, kể cả khi cạnh dài đã ≤ `MAX_EDGE`. */
export const RESIZE_ABOVE_BYTES = 1.5 * 1024 * 1024;
/** Giới hạn của `POST /products/{id}/images` (M1). */
export const MAX_UPLOAD_BYTES = 10 * 1024 * 1024;
/** Số byte đầu file đọc để lấy kích thước (EXIF / ICC của điện thoại nằm trong khoảng này). */
export const HEADER_BYTES = 256 * 1024;

/** Ảnh đã giải mã (đã xoay theo EXIF). */
export interface DecodedImage {
  readonly width: number;
  readonly height: number;
  close?: () => void;
}

/** Phần của canvas 2D mà việc thu nhỏ cần. */
export interface DrawContext {
  fillStyle: string | CanvasGradient | CanvasPattern;
  fillRect: (x: number, y: number, w: number, h: number) => void;
  drawImage: (img: never, x: number, y: number, w: number, h: number) => void;
}

export interface ResizeCanvas {
  context: DrawContext;
  toBlob: (type: string, quality: number) => Promise<Blob | null>;
  /** Trả bộ nhớ của canvas ngay (WebView giữ bộ đệm điểm ảnh tới khi GC). */
  release?: () => void;
}

/** Kích thước ảnh **sau** khi xoay theo EXIF, đọc từ đầu file, chưa giải mã. */
export interface ImageSize {
  width: number;
  height: number;
}

/** Phụ thuộc của trình duyệt, truyền giả được trong test (jsdom không có canvas). */
export interface ResizeDeps {
  createImageBitmap: (file: Blob, opts: ImageBitmapOptions) => Promise<DecodedImage>;
  makeCanvas: (w: number, h: number) => ResizeCanvas;
  /** Kích thước từ đầu file (JPEG / PNG / WebP); `null` khi không đọc được (vd. HEIC). */
  probeSize: (file: Blob) => Promise<ImageSize | null>;
}

function browserCanvas(w: number, h: number): ResizeCanvas {
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const context = canvas.getContext('2d');
  if (!context) throw new Error('canvas 2d unavailable');
  return {
    context: context as unknown as DrawContext,
    toBlob: (type, quality) => new Promise((resolve) => canvas.toBlob(resolve, type, quality)),
    release: () => {
      canvas.width = 0;
      canvas.height = 0;
    },
  };
}

/** Đọc `HEADER_BYTES` đầu file rồi [`imageSizeFromHeader`]. */
export async function readImageSize(file: Blob): Promise<ImageSize | null> {
  try {
    const head = new Uint8Array(await file.slice(0, HEADER_BYTES).arrayBuffer());
    return imageSizeFromHeader(head);
  } catch {
    return null;
  }
}

export const browserDeps: ResizeDeps = {
  createImageBitmap: (file, opts) => globalThis.createImageBitmap(file, opts),
  makeCanvas: browserCanvas,
  probeSize: readImageSize,
};

const be16 = (b: Uint8Array, i: number) => (b[i]! << 8) | b[i + 1]!;
const le16 = (b: Uint8Array, i: number) => b[i]! | (b[i + 1]! << 8);
const le24 = (b: Uint8Array, i: number) => b[i]! | (b[i + 1]! << 8) | (b[i + 2]! << 16);
const be32 = (b: Uint8Array, i: number) => be16(b, i) * 0x10000 + be16(b, i + 2);
const ascii = (b: Uint8Array, i: number, s: string) =>
  [...s].every((c, k) => b[i + k] === c.charCodeAt(0));

/** Giá trị thẻ Orientation (0x0112) trong IFD0 của khối EXIF (TIFF bắt đầu ở `t`); mặc định 1. */
function exifOrientation(b: Uint8Array, t: number, end: number): number {
  if (t + 8 > end) return 1;
  const little = b[t] === 0x49 && b[t + 1] === 0x49;
  if (!little && !(b[t] === 0x4d && b[t + 1] === 0x4d)) return 1;
  const u16 = (i: number) => (little ? le16(b, i) : be16(b, i));
  const u32 = (i: number) => (little ? le16(b, i) + le16(b, i + 2) * 0x10000 : be32(b, i));
  const ifd = t + u32(t + 4);
  if (ifd + 2 > end) return 1;
  const count = u16(ifd);
  for (let k = 0; k < count; k += 1) {
    const e = ifd + 2 + k * 12;
    if (e + 12 > end) return 1;
    if (u16(e) === 0x0112) {
      const v = u16(e + 8);
      return v >= 1 && v <= 8 ? v : 1;
    }
  }
  return 1;
}

function jpegSize(b: Uint8Array): ImageSize | null {
  let orientation = 1;
  let i = 2;
  while (i + 4 <= b.length) {
    if (b[i] !== 0xff) return null;
    const m = b[i + 1]!;
    if (m === 0xff) {
      i += 1; // byte đệm
      continue;
    }
    if (m === 0xd8 || m === 0x01 || (m >= 0xd0 && m <= 0xd7)) {
      i += 2; // marker không có độ dài
      continue;
    }
    if (m === 0xd9 || m === 0xda) return null; // hết ảnh / bắt đầu dữ liệu mà chưa thấy SOF
    const len = be16(b, i + 2);
    const isSof = m >= 0xc0 && m <= 0xcf && m !== 0xc4 && m !== 0xc8 && m !== 0xcc;
    if (isSof) {
      if (i + 9 > b.length) return null;
      const height = be16(b, i + 5);
      const width = be16(b, i + 7);
      if (width === 0 || height === 0) return null;
      // Orientation 5–8 xoay 90°: cạnh đổi chỗ.
      return orientation >= 5 ? { width: height, height: width } : { width, height };
    }
    if (m === 0xe1 && ascii(b, i + 4, 'Exif\0\0')) {
      orientation = exifOrientation(b, i + 10, Math.min(b.length, i + 2 + len));
    }
    i += 2 + len;
  }
  return null;
}

function webpSize(b: Uint8Array): ImageSize | null {
  if (b.length < 30) return null;
  if (ascii(b, 12, 'VP8 ')) {
    return { width: le16(b, 26) & 0x3fff, height: le16(b, 28) & 0x3fff };
  }
  if (ascii(b, 12, 'VP8L') && b[20] === 0x2f) {
    const b1 = b[22]!;
    const b2 = b[23]!;
    const b3 = b[24]!;
    return {
      width: 1 + (b[21]! | ((b1 & 0x3f) << 8)),
      height: 1 + ((b1 >> 6) | (b2 << 2) | ((b3 & 0x0f) << 10)),
    };
  }
  if (ascii(b, 12, 'VP8X')) return { width: 1 + le24(b, 24), height: 1 + le24(b, 27) };
  return null;
}

/**
 * Kích thước ảnh JPEG (kể cả xoay EXIF), PNG hoặc WebP từ các byte đầu file, không giải mã.
 * Định dạng khác hoặc đầu file bị cắt trước khung SOF thì `null`.
 */
export function imageSizeFromHeader(b: Uint8Array): ImageSize | null {
  if (b.length >= 4 && b[0] === 0xff && b[1] === 0xd8) return jpegSize(b);
  if (b.length >= 24 && ascii(b, 0, '\x89PNG\r\n\x1a\n') && ascii(b, 12, 'IHDR')) {
    const size = { width: be32(b, 16), height: be32(b, 20) };
    return size.width > 0 && size.height > 0 ? size : null;
  }
  if (b.length >= 16 && ascii(b, 0, 'RIFF') && ascii(b, 8, 'WEBP')) return webpSize(b);
  return null;
}

/** Kích thước vừa khung `max × max`, giữ tỉ lệ, không phóng to. */
export function fitWithin(w: number, h: number, max: number): { w: number; h: number } {
  const scale = Math.min(1, max / Math.max(w, h));
  return {
    w: Math.max(1, Math.round(w * scale)),
    h: Math.max(1, Math.round(h * scale)),
  };
}

/** `IMG_0001.HEIC` → `IMG_0001.jpg`. */
export function jpegName(name: string): string {
  const stem = name.replace(/\.[^./\\]*$/, '');
  return `${stem || 'anh'}.jpg`;
}

function tooLarge(): ApiError {
  return new ApiError('IMAGE_TOO_LARGE', vi.mobile.photos.tooLarge, 0);
}

const near = (a: number, b: number) => Math.abs(a - b) <= 1;

/**
 * Giải mã ảnh cần thu nhỏ. Biết kích thước từ đầu file thì giải mã thẳng ở cỡ đích
 * (`resizeWidth` / `resizeHeight`): ảnh 108 MP không phải bung ra ~430 MB điểm ảnh. Trình duyệt
 * trả cỡ khác mong đợi (vd. áp cỡ trước khi xoay EXIF) thì giải mã lại cỡ gốc như cũ.
 */
async function decode(file: File, size: ImageSize | null, deps: ResizeDeps): Promise<DecodedImage> {
  const plain: ImageBitmapOptions = { imageOrientation: 'from-image' };
  if (size && Math.max(size.width, size.height) > MAX_EDGE) {
    const { w, h } = fitWithin(size.width, size.height, MAX_EDGE);
    try {
      const img = await deps.createImageBitmap(file, {
        ...plain,
        resizeWidth: w,
        resizeHeight: h,
        resizeQuality: 'high',
      });
      if (near(img.width, w) && near(img.height, h)) return img;
      img.close?.();
    } catch {
      // Thử lại cỡ gốc bên dưới.
    }
  }
  return deps.createImageBitmap(file, plain);
}

/**
 * Chuẩn bị một ảnh trước khi tải lên máy chính (A11, RF6): ảnh có cạnh dài > 2048 px hoặc file
 * > 1,5 MB được vẽ lại (nền trắng, đã xoay theo EXIF) thành JPEG 0,85 cạnh dài ≤ 2048 px, nên ảnh
 * 50–108 MP của điện thoại không vượt giới hạn 40 MP / 10 MB của máy chính. Ảnh nhỏ giữ nguyên.
 * Không giải mã được: file ≤ 10 MB gửi nguyên để máy chính báo lỗi định dạng; lớn hơn thì báo
 * `IMAGE_TOO_LARGE` ngay.
 */
export async function prepareUpload(file: File, deps: ResizeDeps = browserDeps): Promise<File> {
  const size = await deps.probeSize(file).catch(() => null);
  if (size && Math.max(size.width, size.height) <= MAX_EDGE && file.size <= RESIZE_ABOVE_BYTES) {
    return file;
  }
  let img: DecodedImage;
  try {
    img = await decode(file, size, deps);
  } catch {
    if (file.size <= MAX_UPLOAD_BYTES) return file;
    throw tooLarge();
  }
  let canvas: ResizeCanvas | null = null;
  try {
    if (Math.max(img.width, img.height) <= MAX_EDGE && file.size <= RESIZE_ABOVE_BYTES) {
      return file;
    }
    const { w, h } = fitWithin(img.width, img.height, MAX_EDGE);
    canvas = deps.makeCanvas(w, h);
    const ctx = canvas.context;
    // Ảnh PNG / WebP có kênh alpha: JPEG không có trong suốt, nền mặc định sẽ thành đen.
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, w, h);
    ctx.drawImage(img as never, 0, 0, w, h);
    const blob = await canvas.toBlob('image/jpeg', JPEG_QUALITY);
    if (!blob) {
      if (file.size <= MAX_UPLOAD_BYTES) return file;
      throw tooLarge();
    }
    return new File([blob], jpegName(file.name), { type: 'image/jpeg' });
  } finally {
    canvas?.release?.();
    img.close?.();
  }
}
