import { fireEvent, render, screen } from '@testing-library/react';
import { vi as t } from '@/locales/vi';
import { ScanBar } from './ScanBar';

const native = vi.hoisted(() => ({ canScanCamera: vi.fn(() => false) }));
vi.mock('@/lib/native', () => native);

function typeAndSubmit(text: string) {
  const input = screen.getByRole('textbox', { name: t.scanner.manualLabel });
  fireEvent.change(input, { target: { value: text } });
  fireEvent.click(screen.getByRole('button', { name: t.scanner.add }));
  return input as HTMLInputElement;
}

describe('ScanBar', () => {
  it('ô nhập tay gửi mã (bỏ khoảng trắng, xoá ô); chuỗi posstudio:// đi qua onQr (A9)', () => {
    const onCode = vi.fn();
    const onQr = vi.fn();
    render(<ScanBar onCode={onCode} onQr={onQr} />);
    // Trình duyệt / desktop: không có nút camera, vẫn có ô nhập tay.
    expect(screen.queryByRole('button', { name: t.scanner.camera })).toBeNull();
    const input = typeAndSubmit(' 8934588012345 ');
    expect(onCode).toHaveBeenCalledWith('8934588012345', 'manual');
    expect(input.value).toBe('');
    expect(input.inputMode).toBe('numeric');
    typeAndSubmit('posstudio://pair?v=1&s=s&c=123456&u=http://10.0.0.2:47615');
    expect(onQr).toHaveBeenCalledWith('posstudio://pair?v=1&s=s&c=123456&u=http://10.0.0.2:47615');
    expect(onCode).toHaveBeenCalledTimes(1);
  });

  it('Android có nút "Quét camera"; khoá thì nút và ô bị tắt', () => {
    native.canScanCamera.mockReturnValue(true);
    render(<ScanBar onCode={vi.fn()} disabled />);
    expect(
      (screen.getByRole('button', { name: t.scanner.camera }) as HTMLButtonElement).disabled,
    ).toBe(true);
    expect(
      (screen.getByRole('textbox', { name: t.scanner.manualLabel }) as HTMLInputElement).disabled,
    ).toBe(true);
  });
});
