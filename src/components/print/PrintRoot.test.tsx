import { act } from '@testing-library/react';

const native = vi.hoisted(() => ({ printPage: vi.fn(() => Promise.resolve()) }));
vi.mock('@/lib/native', async (orig) => ({ ...(await orig<object>()), ...native }));

import { PRINT_CLEANUP_MS, printDocument } from './PrintRoot';

const PAGE = '@page { size: 74mm 22mm; margin: 0; }';

afterEach(() => {
  window.dispatchEvent(new Event('afterprint'));
  vi.useRealTimers();
});

describe('printDocument', () => {
  it('printDocument: #print-root có nội dung và @page đúng lúc gọi printPage, gỡ sau afterprint', async () => {
    let seen: { text: string; css: string; outsideRoot: boolean } | null = null;
    native.printPage.mockImplementationOnce(() => {
      const host = document.getElementById('print-root');
      seen = {
        text: host?.textContent ?? '',
        css: host?.querySelector('style')?.textContent ?? '',
        outsideRoot: host?.parentElement === document.body,
      };
      return Promise.resolve();
    });
    await act(() => printDocument({ pageCss: PAGE, render: () => <p>Tem thử</p> }));
    expect(native.printPage).toHaveBeenCalledTimes(1);
    expect(seen).toEqual({
      text: expect.stringContaining('Tem thử'),
      css: PAGE,
      outsideRoot: true,
    });
    // Vẫn còn tới khi hộp thoại in đóng.
    expect(document.getElementById('print-root')).not.toBeNull();
    act(() => window.dispatchEvent(new Event('afterprint')));
    expect(document.getElementById('print-root')).toBeNull();
  });

  it('không có afterprint thì gỡ sau 60 s; lệnh in lỗi thì gỡ ngay và trả lỗi', async () => {
    await act(() => printDocument({ pageCss: PAGE, render: () => <p>A</p> }));
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    // Bản in mới thay bản cũ: chỉ có một #print-root.
    native.printPage.mockRejectedValueOnce('PRINT_FAILED');
    await expect(printDocument({ pageCss: PAGE, render: () => <p>B</p> })).rejects.toBe(
      'PRINT_FAILED',
    );
    expect(document.getElementById('print-root')).toBeNull();

    await act(() => printDocument({ pageCss: PAGE, render: () => <p>C</p> }));
    expect(document.querySelectorAll('#print-root')).toHaveLength(1);
    act(() => vi.advanceTimersByTime(PRINT_CLEANUP_MS - 1));
    expect(document.getElementById('print-root')).not.toBeNull();
    act(() => vi.advanceTimersByTime(1));
    expect(document.getElementById('print-root')).toBeNull();
  });
});
