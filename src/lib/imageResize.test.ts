import { ApiError } from '@/lib/api/errors';
import { fitWithin, jpegName, prepareUpload } from './imageResize';
import type { DecodedImage, ResizeDeps } from './imageResize';

const MB = 1024 * 1024;

/** File giả có kích thước cho trước (không cấp phát cả khối dữ liệu). */
function fakeFile(name: string, size: number, type = 'image/jpeg'): File {
  const f = new File(['x'], name, { type });
  Object.defineProperty(f, 'size', { value: size });
  return f;
}

function deps(img: DecodedImage | Error) {
  const ops: string[] = [];
  const calls = {
    decode: [] as [Blob, ImageBitmapOptions][],
    canvas: [] as [number, number][],
    toBlob: [] as [string, number][],
  };
  const d: ResizeDeps = {
    createImageBitmap: (file, opts) => {
      calls.decode.push([file, opts]);
      return img instanceof Error ? Promise.reject(img) : Promise.resolve(img);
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
      };
    },
  };
  return { d, ops, calls };
}

describe('imageResize', () => {
  it('fitWithin: 4000×3000 → 2048×1536; 3000×4000 → 1536×2048; 800×600 giữ nguyên', () => {
    expect(fitWithin(4000, 3000, 2048)).toEqual({ w: 2048, h: 1536 });
    expect(fitWithin(3000, 4000, 2048)).toEqual({ w: 1536, h: 2048 });
    expect(fitWithin(800, 600, 2048)).toEqual({ w: 800, h: 600 });
    expect(fitWithin(12000, 9000, 2048)).toEqual({ w: 2048, h: 1536 });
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
