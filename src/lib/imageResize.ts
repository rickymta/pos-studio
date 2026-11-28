import { ApiError } from '@/lib/api/errors';
import { vi } from '@/locales/vi';

/** Cạnh dài tối đa của ảnh tải lên từ điện thoại (A11). Máy chính vẫn tự thu về 1024 / 256 px. */
export const MAX_EDGE = 2048;
export const JPEG_QUALITY = 0.85;
/** File lớn hơn mức này thì luôn nén lại, kể cả khi cạnh dài đã ≤ `MAX_EDGE`. */
export const RESIZE_ABOVE_BYTES = 1.5 * 1024 * 1024;
/** Giới hạn của `POST /products/{id}/images` (M1). */
export const MAX_UPLOAD_BYTES = 10 * 1024 * 1024;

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
}

/** Phụ thuộc của trình duyệt, truyền giả được trong test (jsdom không có canvas). */
export interface ResizeDeps {
  createImageBitmap: (file: Blob, opts: ImageBitmapOptions) => Promise<DecodedImage>;
  makeCanvas: (w: number, h: number) => ResizeCanvas;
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
  };
}

export const browserDeps: ResizeDeps = {
  createImageBitmap: (file, opts) => globalThis.createImageBitmap(file, opts),
  makeCanvas: browserCanvas,
};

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

/**
 * Chuẩn bị một ảnh trước khi tải lên máy chính (A11, RF6): ảnh có cạnh dài > 2048 px hoặc file
 * > 1,5 MB được vẽ lại (nền trắng, đã xoay theo EXIF) thành JPEG 0,85 cạnh dài ≤ 2048 px, nên ảnh
 * 50–108 MP của điện thoại không vượt giới hạn 40 MP / 10 MB của máy chính. Ảnh nhỏ giữ nguyên.
 * Không giải mã được: file ≤ 10 MB gửi nguyên để máy chính báo lỗi định dạng; lớn hơn thì báo
 * `IMAGE_TOO_LARGE` ngay.
 */
export async function prepareUpload(file: File, deps: ResizeDeps = browserDeps): Promise<File> {
  let img: DecodedImage;
  try {
    img = await deps.createImageBitmap(file, { imageOrientation: 'from-image' });
  } catch {
    if (file.size <= MAX_UPLOAD_BYTES) return file;
    throw new ApiError('IMAGE_TOO_LARGE', vi.mobile.photos.tooLarge, 0);
  }
  try {
    if (Math.max(img.width, img.height) <= MAX_EDGE && file.size <= RESIZE_ABOVE_BYTES) {
      return file;
    }
    const { w, h } = fitWithin(img.width, img.height, MAX_EDGE);
    const canvas = deps.makeCanvas(w, h);
    const ctx = canvas.context;
    // Ảnh PNG / WebP có kênh alpha: JPEG không có trong suốt, nền mặc định sẽ thành đen.
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, w, h);
    ctx.drawImage(img as never, 0, 0, w, h);
    const blob = await canvas.toBlob('image/jpeg', JPEG_QUALITY);
    if (!blob) {
      if (file.size <= MAX_UPLOAD_BYTES) return file;
      throw new ApiError('IMAGE_TOO_LARGE', vi.mobile.photos.tooLarge, 0);
    }
    return new File([blob], jpegName(file.name), { type: 'image/jpeg' });
  } finally {
    img.close?.();
  }
}
