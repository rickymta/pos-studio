import { ApiError } from '@/lib/api/errors';
import { fitWithin, imageSizeFromHeader, jpegName, prepareUpload } from './imageResize';
import type { DecodedImage, ImageSize, ResizeDeps } from './imageResize';

const MB = 1024 * 1024;

/** File giả có kích thước cho trước (không cấp phát cả khối dữ liệu). */
function fakeFile(name: string, size: number, type = 'image/jpeg'): File {
  const f = new File(['x'], name, { type });
  Object.defineProperty(f, 'size', { value: size });
  return f;
}

/**
 * Trình duyệt giả. `decoded` = ảnh trả về theo opts (mặc định: đúng cỡ yêu cầu nếu có
 * `resizeWidth`, không thì `img`).
 */
function deps(
  img: DecodedImage | Error,
  probe: ImageSize | null = null,
  decoded?: (opts: ImageBitmapOptions) => DecodedImage | Error | undefined,
) {
  const ops: string[] = [];
  const calls = {
    decode: [] as [Blob, ImageBitmapOptions][],
    canvas: [] as [number, number][],
    toBlob: [] as [string, number][],
    released: 0,
  };
  const d: ResizeDeps = {
    probeSize: () => Promise.resolve(probe),
    createImageBitmap: (file, opts) => {
      calls.decode.push([file, opts]);
      const out =
        decoded?.(opts) ??
        (opts.resizeWidth && !(img instanceof Error)
          ? { ...img, width: opts.resizeWidth, height: opts.resizeHeight ?? 0 }
          : img);
      return out instanceof Error ? Promise.reject(out) : Promise.resolve(out);
    },
    makeCanvas: (w, h) => {
      calls.canvas.push([w, h]);
      const context = {
        fillStyle: '' as string | CanvasGradient | CanvasPattern,
        fillRect: (x: number, y: number, fw: number, fh: number) =>
          ops.push(`fill ${String(context.fillStyle)} ${x},${y},${fw},${fh}`),
        drawImage: (_img: never, x: number, y: number, dw: number, dh: number) =>
          ops.push(`draw ${x},${y},${dw},${dh}`),
      };
      return {
        context,
        toBlob: (type, quality) => {
          calls.toBlob.push([type, quality]);
          return Promise.resolve(new Blob(['jpeg'], { type }));
        },
        release: () => {
          calls.released += 1;
        },
      };
    },
  };
  return { d, ops, calls };
}

// ===== Đầu file giả =====

const bytes = (...parts: (number[] | string)[]) =>
  Uint8Array.from(
    parts.flatMap((p) => (typeof p === 'string' ? [...p].map((c) => c.charCodeAt(0)) : p)),
  );
const u16be = (v: number) => [v >> 8, v & 0xff];

/** JPEG: SOI, (APP1 EXIF có Orientation), APP2 đệm, SOF0 `w × h`. */
function jpegHeader(w: number, h: number, orientation?: number, little = false): Uint8Array {
  const exif: number[] = [];
  if (orientation !== undefined) {
    const s16 = (v: number) => (little ? [v & 0xff, v >> 8] : u16be(v));
    const s32 = (v: number) => (little ? [v, 0, 0, 0] : [0, 0, 0, v]);
    const tiff = [
      ...(little ? [0x49, 0x49] : [0x4d, 0x4d]),
      ...s16(42),
      ...s32(8),
      ...s16(2), // 2 thẻ
      ...s16(0x010f), // Make (bỏ qua)
      ...s16(2),
      ...s32(1),
      ...s32(0),
      ...s16(0x0112), // Orientation
      ...s16(3),
      ...s32(1),
      ...s16(orientation),
      0,
      0,
      ...s32(0),
    ];
    const body = [...bytes('Exif\0\0'), ...tiff];
    exif.push(0xff, 0xe1, ...u16be(body.length + 2), ...body);
  }
  const pad = new Array<number>(300).fill(0);
  return bytes(
    [0xff, 0xd8],
    exif,
    [0xff, 0xe2, ...u16be(pad.length + 2), ...pad],
    [0xff, 0xc0, ...u16be(17), 8, ...u16be(h), ...u16be(w), 3],
    new Array<number>(9).fill(0),
  );
}

describe('imageResize', () => {
  it('fitWithin: 4000×3000 → 2048×1536; 3000×4000 → 1536×2048; 800×600 giữ nguyên', () => {
    expect(fitWithin(4000, 3000, 2048)).toEqual({ w: 2048, h: 1536 });
    expect(fitWithin(3000, 4000, 2048)).toEqual({ w: 1536, h: 2048 });
    expect(fitWithin(800, 600, 2048)).toEqual({ w: 800, h: 600 });
    expect(fitWithin(12000, 9000, 2048)).toEqual({ w: 2048, h: 1536 });
  });

  it('imageSizeFromHeader: JPEG (EXIF xoay 90° đổi cạnh, cả II lẫn MM), PNG, WebP; định dạng lạ → null', () => {
    expect(imageSizeFromHeader(jpegHeader(4000, 3000))).toEqual({ width: 4000, height: 3000 });
    expect(imageSizeFromHeader(jpegHeader(4500, 3000, 6))).toEqual({ width: 3000, height: 4500 });
    expect(imageSizeFromHeader(jpegHeader(4500, 3000, 8, true))).toEqual({
      width: 3000,
      height: 4500,
    });
    expect(imageSizeFromHeader(jpegHeader(4500, 3000, 3, true))).toEqual({
      width: 4500,
      height: 3000,
    });
    // Đầu file bị cắt trước SOF.
    expect(imageSizeFromHeader(jpegHeader(4000, 3000).slice(0, 200))).toBeNull();

    const png = bytes(
      '\x89PNG\r\n\x1a\n',
      [0, 0, 0, 13],
      'IHDR',
      [0, 0, 0x0b, 0xb8, 0, 0, 0x11, 0x94],
    );
    expect(imageSizeFromHeader(png)).toEqual({ width: 3000, height: 4500 });

    const vp8x = bytes(
      'RIFF',
      [0, 0, 0, 0],
      'WEBP',
      'VP8X',
      [10, 0, 0, 0, 0, 0, 0, 0],
      [0xb7, 0x0b, 0], // 3000 - 1
      [0x93, 0x11, 0], // 4500 - 1
    );
    expect(imageSizeFromHeader(vp8x)).toEqual({ width: 3000, height: 4500 });
    const vp8 = bytes(
      'RIFF',
      [0, 0, 0, 0],
      'WEBP',
      'VP8 ',
      [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
      [0xb8, 0x0b, 0x94, 0x11],
    );
    expect(imageSizeFromHeader(vp8)).toEqual({ width: 3000, height: 4500 });

    expect(imageSizeFromHeader(bytes('....ftypheic', new Array<number>(20).fill(0)))).toBeNull();
    expect(imageSizeFromHeader(new Uint8Array())).toBeNull();
  });

  it('prepareUpload: ảnh 12 MP 4 MB → JPEG ≤ 2048 px, nền trắng được vẽ trước, createImageBitmap gọi với imageOrientation from-image', async () => {
    const close = vi.fn();
    const { d, ops, calls } = deps({ width: 4000, height: 3000, close });
    const src = fakeFile('IMG_0001.png', 4 * MB, 'image/png');
    const out = await prepareUpload(src, d);
    expect(calls.decode).toEqual([[src, { imageOrientation: 'from-image' }]]);
    expect(calls.canvas).toEqual([[2048, 1536]]);
    expect(ops).toEqual(['fill #ffffff 0,0,2048,1536', 'draw 0,0,2048,1536']);
    expect(calls.toBlob).toEqual([['image/jpeg', 0.85]]);
    expect(out).not.toBe(src);
    expect(out.name).toBe('IMG_0001.jpg');
    expect(out.type).toBe('image/jpeg');
    expect(close).toHaveBeenCalledOnce();
    // Canvas được trả bộ nhớ sau toBlob.
    expect(calls.released).toBe(1);
  });

  it('prepareUpload: biết cỡ từ đầu file (108 MP) → giải mã thẳng ở cỡ đích, không bung ảnh gốc', async () => {
    const close = vi.fn();
    const { d, ops, calls } = deps({ width: 0, height: 0, close }, { width: 12000, height: 9000 });
    const src = fakeFile('IMG_108MP.jpg', 30 * MB);
    const out = await prepareUpload(src, d);
    expect(calls.decode).toEqual([
      [
        src,
        {
          imageOrientation: 'from-image',
          resizeWidth: 2048,
          resizeHeight: 1536,
          resizeQuality: 'high',
        },
      ],
    ]);
    expect(calls.canvas).toEqual([[2048, 1536]]);
    expect(ops).toEqual(['fill #ffffff 0,0,2048,1536', 'draw 0,0,2048,1536']);
    expect(out.type).toBe('image/jpeg');
    expect(close).toHaveBeenCalledOnce();
    expect(calls.released).toBe(1);
  });

  it('prepareUpload: ảnh dọc 3000×4500 (EXIF xoay) → 1365×2048', async () => {
    const { d, calls } = deps({ width: 0, height: 0 }, { width: 3000, height: 4500 });
    await prepareUpload(fakeFile('doc.jpg', 5 * MB), d);
    expect(calls.decode[0]![1]).toMatchObject({ resizeWidth: 1365, resizeHeight: 2048 });
    expect(calls.canvas).toEqual([[1365, 2048]]);
  });

  it('prepareUpload: trình duyệt trả cỡ khác mong đợi (áp cỡ trước khi xoay) → giải mã lại cỡ gốc', async () => {
    const first = vi.fn();
    const { d, calls } = deps(
      { width: 3000, height: 4500 },
      { width: 3000, height: 4500 },
      (opts) => (opts.resizeWidth ? { width: 2048, height: 1365, close: first } : undefined),
    );
    await prepareUpload(fakeFile('doc.jpg', 5 * MB), d);
    expect(calls.decode.map(([, o]) => o)).toEqual([
      expect.objectContaining({ resizeWidth: 1365 }),
      { imageOrientation: 'from-image' },
    ]);
    expect(first).toHaveBeenCalledOnce();
    expect(calls.canvas).toEqual([[1365, 2048]]);
  });

  it('prepareUpload: ảnh nhỏ cạnh nhưng file > 1,5 MB vẫn nén lại (giữ kích thước)', async () => {
    const { d, calls } = deps({ width: 1600, height: 1200 });
    const out = await prepareUpload(fakeFile('a.jpg', 2 * MB), d);
    expect(calls.canvas).toEqual([[1600, 1200]]);
    expect(out.type).toBe('image/jpeg');
  });

  it('prepareUpload: ảnh 1000×800 300 KB → trả nguyên file', async () => {
    const close = vi.fn();
    const { d, calls } = deps({ width: 1000, height: 800, close });
    const src = fakeFile('small.jpg', 300 * 1024);
    expect(await prepareUpload(src, d)).toBe(src);
    expect(calls.canvas).toEqual([]);
    expect(close).toHaveBeenCalledOnce();
    // Biết cỡ từ đầu file: không giải mã gì cả.
    const probed = deps({ width: 1000, height: 800 }, { width: 1000, height: 800 });
    expect(await prepareUpload(src, probed.d)).toBe(src);
    expect(probed.calls.decode).toEqual([]);
  });

  it('prepareUpload: giải mã lỗi, file 2 MB → trả nguyên; file 12 MB → IMAGE_TOO_LARGE', async () => {
    const { d } = deps(new Error('decode'));
    const small = fakeFile('x.heic', 2 * MB, 'image/heic');
    expect(await prepareUpload(small, d)).toBe(small);
    const big = fakeFile('y.heic', 12 * MB, 'image/heic');
    const err = await prepareUpload(big, d).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).code).toBe('IMAGE_TOO_LARGE');
  });

  it('jpegName đổi đuôi, giữ tên', () => {
    expect(jpegName('IMG_0001.HEIC')).toBe('IMG_0001.jpg');
    expect(jpegName('anh.chup.png')).toBe('anh.chup.jpg');
    expect(jpegName('noext')).toBe('noext.jpg');
  });
});
