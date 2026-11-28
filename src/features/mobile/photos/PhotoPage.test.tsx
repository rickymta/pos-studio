import { fireEvent, screen, within } from '@testing-library/react';
import type { Product } from '@/features/catalog/productModel';
import { COCA, COCA_HIT } from '@/features/mobile/lookup/lookup.fixtures';
import { vi as t } from '@/locales/vi';
import { scanFeedback } from '@/lib/scanner/feedback';
import { useToasts } from '@/lib/toast';
import { useConnection } from '@/stores/connection';
import { useSession } from '@/stores/session';
import { json, loginAs, renderMobile, stubApi } from '@/test/mobile';
import type { Call } from '@/test/mobile';

vi.mock('@/lib/scanner/feedback', () => ({ scanFeedback: vi.fn() }));

const p = t.mobile.photos;
const EDITOR = ['product.view', 'product.edit'];
const CASHIER = ['product.view', 'sale.sell'];

interface FakeServer {
  product: Product;
  calls: Call[];
}

function withImages(ids: string[]): Product {
  return {
    ...COCA,
    images: ids.map((id, i) => ({ id, sort: i, is_primary: i === 0 })),
    primary_image_id: ids[0] ?? null,
  };
}

/** Máy chính giả: hàng `p1`, ảnh trong bộ nhớ; file tên `bad*` bị từ chối. */
function photoServer(initial: Product = withImages(['img1'])): FakeServer {
  const srv: FakeServer = { product: initial, calls: [] };
  let n = 0;
  const setImages = (ids: string[]) => {
    srv.product = withImages(ids);
  };
  srv.calls = stubApi((c) => {
    const key = `${c.method} ${c.path}`;
    if (key === 'GET /api/v1/barcodes/8934588012345') return json(200, COCA_HIT);
    if (key === 'GET /api/v1/products/p1') return json(200, srv.product);
    if (key === 'POST /api/v1/products/p1/images') {
      const file = (c.body as FormData).get('file') as File;
      if (file.name.startsWith('bad')) {
        return json(400, { code: 'IMAGE_INVALID', message: 'Ảnh không đúng định dạng' });
      }
      n += 1;
      const id = `new${n}`;
      setImages([...srv.product.images.map((i) => i.id), id]);
      return json(201, { id, sort: srv.product.images.length - 1, is_primary: false });
    }
    if (key === 'PUT /api/v1/products/p1/images/order') {
      setImages((c.body as { ids: string[] }).ids);
      return new Response(null, { status: 204 });
    }
    const del = /^DELETE \/api\/v1\/products\/p1\/images\/(.+)$/.exec(key)?.[1];
    if (del) {
      setImages(srv.product.images.map((i) => i.id).filter((x) => x !== del));
      return new Response(null, { status: 204 });
    }
    return undefined;
  });
  return srv;
}

const uploads = (srv: FakeServer) =>
  srv.calls
    .filter((c) => c.method === 'POST' && c.path === '/api/v1/products/p1/images')
    .map((c) => ((c.body as FormData).get('file') as File).name);
const productGets = (srv: FakeServer) =>
  srv.calls.filter((c) => c.method === 'GET' && c.path === '/api/v1/products/p1').length;

const jpeg = (name: string) => new File(['jpeg-bytes'], name, { type: 'image/jpeg' });

function choose(label: string, files: File[]) {
  fireEvent.change(screen.getByLabelText(label), { target: { files } });
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useConnection.getState().reset();
  useToasts.setState({ items: [] });
  vi.mocked(scanFeedback).mockClear();
});
afterEach(() => vi.unstubAllGlobals());

describe('PhotoPage', () => {
  it('input Chụp ảnh có capture="environment" và accept="image/*"', async () => {
    loginAs(EDITOR, 'chu');
    photoServer();
    renderMobile('/photos/p1');
    await screen.findByText('Coca-Cola');
    const cam = screen.getByLabelText(p.capture) as HTMLInputElement;
    expect(cam.type).toBe('file');
    expect(cam.getAttribute('capture')).toBe('environment');
    expect(cam.accept).toBe('image/*');
    expect(cam.multiple).toBe(false);
    const gallery = screen.getByLabelText(p.gallery) as HTMLInputElement;
    expect(gallery.accept).toBe('image/*');
    expect(gallery.multiple).toBe(true);
    expect(gallery.hasAttribute('capture')).toBe(false);
  });

  it('PhotoPage: chụp 2 ảnh → 2 lần upload theo thứ tự, làm mới product; ảnh lỗi thứ nhất vẫn tải ảnh thứ hai', async () => {
    loginAs(EDITOR, 'chu');
    const srv = photoServer();
    renderMobile('/photos/p1');
    await screen.findByText(p.count(1));
    const before = productGets(srv);

    choose(p.gallery, [jpeg('a.jpg'), jpeg('b.jpg')]);
    expect(await screen.findByText(p.uploaded(2))).toBeTruthy();
    expect(uploads(srv)).toEqual(['a.jpg', 'b.jpg']);
    await vi.waitFor(() => expect(productGets(srv)).toBeGreaterThan(before));
    expect(await screen.findByText(p.count(3))).toBeTruthy();

    choose(p.capture, [jpeg('bad.jpg')]);
    expect(
      await screen.findByText(p.fileFailed('bad.jpg', 'Ảnh không đúng định dạng')),
    ).toBeTruthy();
    choose(p.gallery, [jpeg('bad2.jpg'), jpeg('c.jpg')]);
    expect(
      await screen.findByText(p.fileFailed('bad2.jpg', 'Ảnh không đúng định dạng')),
    ).toBeTruthy();
    expect(await screen.findByText(p.uploaded(1))).toBeTruthy();
    expect(uploads(srv)).toEqual(['a.jpg', 'b.jpg', 'bad.jpg', 'bad2.jpg', 'c.jpg']);
    expect(await screen.findByText(p.count(4))).toBeTruthy();
  });

  it('PhotoPage: Đặt làm ảnh đại diện → PUT order với ảnh đó đứng đầu', async () => {
    loginAs(EDITOR, 'chu');
    const srv = photoServer(withImages(['img1', 'img2', 'img3']));
    renderMobile('/photos/p1');
    fireEvent.click(await screen.findByRole('button', { name: p.image(3) }));
    const sheet = await screen.findByRole('dialog', { name: p.sheetTitle });
    fireEvent.click(within(sheet).getByRole('button', { name: p.makePrimary }));
    expect(await screen.findByText(p.primaryDone)).toBeTruthy();
    expect(srv.calls.find((c) => c.method === 'PUT')?.body).toEqual({
      ids: ['img3', 'img1', 'img2'],
    });
    // Ảnh đầu (đại diện) không có nút "Đặt làm ảnh đại diện".
    fireEvent.click(await screen.findByRole('button', { name: `${p.image(1)} · ${p.primary}` }));
    const first = await screen.findByRole('dialog', { name: p.sheetTitle });
    expect(within(first).queryByRole('button', { name: p.makePrimary })).toBeNull();
  });

  it('Xoá ảnh qua hộp xác nhận → DELETE', async () => {
    loginAs(EDITOR, 'chu');
    const srv = photoServer(withImages(['img1', 'img2']));
    renderMobile('/photos/p1');
    fireEvent.click(await screen.findByRole('button', { name: p.image(2) }));
    const sheet = await screen.findByRole('dialog', { name: p.sheetTitle });
    fireEvent.click(within(sheet).getByRole('button', { name: p.remove }));
    const confirm = await screen.findByRole('alertdialog', { name: p.removeTitle });
    fireEvent.click(within(confirm).getByRole('button', { name: p.remove }));
    expect(await screen.findByText(p.removed)).toBeTruthy();
    expect(srv.calls.find((c) => c.method === 'DELETE')?.path).toBe(
      '/api/v1/products/p1/images/img2',
    );
    expect(await screen.findByText(p.count(1))).toBeTruthy();
  });

  it('PhotoPage: thu_ngan (không product.edit) không thấy nút Chụp / Xoá', async () => {
    loginAs(CASHIER, 'thu_ngan', 'Thu ngân');
    photoServer(withImages(['img1', 'img2']));
    renderMobile('/photos/p1');
    expect(await screen.findByText(p.readOnly)).toBeTruthy();
    expect(screen.queryByLabelText(p.capture)).toBeNull();
    expect(screen.queryByLabelText(p.gallery)).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: p.image(2) }));
    const sheet = await screen.findByRole('dialog', { name: p.sheetTitle });
    expect(within(sheet).getByRole('img', { name: p.image(2) })).toBeTruthy();
    expect(within(sheet).queryByRole('button', { name: p.remove })).toBeNull();
    expect(within(sheet).queryByRole('button', { name: p.makePrimary })).toBeNull();
  });

  it('offline → nút Chụp / Chọn ảnh bị khoá', async () => {
    loginAs(EDITOR, 'chu');
    photoServer();
    renderMobile('/photos/p1');
    await screen.findByText('Coca-Cola');
    expect((screen.getByLabelText(p.capture) as HTMLInputElement).disabled).toBe(false);
    useConnection.getState().setStatus('offline', { reason: 'lost', attempt: 1 });
    await vi.waitFor(() =>
      expect((screen.getByLabelText(p.capture) as HTMLInputElement).disabled).toBe(true),
    );
    expect((screen.getByLabelText(p.gallery) as HTMLInputElement).disabled).toBe(true);
  });

  it('/photos: quét mã → mở ảnh của hàng; mã lạ → báo không tìm thấy', async () => {
    loginAs(EDITOR, 'chu');
    photoServer();
    const { router } = renderMobile('/photos');
    const input = await screen.findByRole('textbox', { name: t.scanner.manualLabel });
    fireEvent.change(input, { target: { value: '1111111111116' } });
    fireEvent.click(screen.getByRole('button', { name: t.scanner.add }));
    expect(await screen.findByText(p.notFound('1111111111116'))).toBeTruthy();
    expect(scanFeedback).toHaveBeenCalledWith('error');

    fireEvent.change(input, { target: { value: '8934588012345' } });
    fireEvent.click(screen.getByRole('button', { name: t.scanner.add }));
    await vi.waitFor(() => expect(router.state.location.pathname).toBe('/photos/p1'));
    expect(await screen.findByText(p.count(1))).toBeTruthy();
  });
});
