import { fireEvent, render, screen } from '@testing-library/react';
import { vi as t } from '@/locales/vi';
import { Modal } from './Modal';

function fakeMatchMedia(narrow: boolean) {
  vi.stubGlobal(
    'matchMedia',
    vi.fn((q: string) => ({
      matches: narrow && q.includes('max-width'),
      media: q,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })),
  );
}

afterEach(() => vi.unstubAllGlobals());

describe('Modal', () => {
  it('Modal: dưới 640 px có lớp bottom sheet (matchMedia giả)', () => {
    fakeMatchMedia(true);
    const onClose = vi.fn();
    render(
      <Modal open title="Sửa hàng" onClose={onClose} footer={<button type="button">Lưu</button>}>
        nội dung
      </Modal>,
    );
    const dialog = screen.getByRole('dialog', { name: 'Sửa hàng' });
    expect(dialog.hasAttribute('data-sheet')).toBe(true);
    expect(dialog.className).toContain('bottom-0');
    expect(dialog.className).toContain('inset-x-0');
    expect(screen.getByText('nội dung')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Lưu' })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.catalog.common.close }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('màn rộng (hoặc không có matchMedia): hộp giữa màn như cũ', () => {
    fakeMatchMedia(false);
    const view = render(
      <Modal open title="Sửa hàng" onClose={vi.fn()} widthClass="w-[40rem]">
        nội dung
      </Modal>,
    );
    let dialog = screen.getByRole('dialog', { name: 'Sửa hàng' });
    expect(dialog.hasAttribute('data-sheet')).toBe(false);
    expect(dialog.className).toContain('w-[40rem]');
    view.unmount();

    vi.unstubAllGlobals();
    render(
      <Modal open title="Sửa hàng" onClose={vi.fn()}>
        nội dung
      </Modal>,
    );
    dialog = screen.getByRole('dialog', { name: 'Sửa hàng' });
    expect(dialog.hasAttribute('data-sheet')).toBe(false);
  });
});
