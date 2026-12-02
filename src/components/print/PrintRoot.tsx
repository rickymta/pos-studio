// Vùng in qua hộp thoại của hệ điều hành (T17): dựng nội dung vào `#print-root` (ngoài `#root`,
// `@media print` trong index.css chỉ hiện vùng này), thêm `@page` của mẫu, gọi `printPage()`, rồi
// gỡ khi `afterprint` (tối đa 60 s sau khi lệnh in trả về). Dùng cho tem và phiếu A4.
import type { ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { createRoot } from 'react-dom/client';
import type { Root } from 'react-dom/client';
import { printPage } from '@/lib/native';

export const PRINT_ROOT_ID = 'print-root';
/** Phiếu A4 dọc (phiếu chốt ca, phiếu nhập), lề 12 mm: vùng in rộng 186 mm. */
export const A4_PAGE_CSS = '@page { size: A4 portrait; margin: 12mm; }';
/** Gỡ vùng in muộn nhất sau từng này kể từ khi lệnh in trả về (vỏ không phát `afterprint`). */
export const PRINT_CLEANUP_MS = 60_000;

interface Mounted {
  root: Root;
  host: HTMLElement;
  dispose: () => void;
}

let mounted: Mounted | null = null;

function frame(): Promise<void> {
  return new Promise((resolve) => {
    if (typeof requestAnimationFrame === 'function') requestAnimationFrame(() => resolve());
    else setTimeout(resolve, 16);
  });
}

function unmount() {
  const m = mounted;
  if (!m) return;
  mounted = null;
  m.dispose();
  m.root.unmount();
  m.host.remove();
}

export interface PrintJob {
  /** CSS `@page`, ví dụ `@page { size: 74mm 22mm; margin: 0; }`. */
  pageCss: string;
  render: () => ReactNode;
}

/**
 * In `render()` qua hộp thoại in. Promise xong khi lệnh in trả về (trình duyệt: sau khi hộp thoại
 * đóng); vùng in được gỡ khi `afterprint` hoặc sau `PRINT_CLEANUP_MS`. Lệnh in lỗi thì gỡ ngay
 * và trả lỗi.
 */
export async function printDocument({ pageCss, render }: PrintJob): Promise<void> {
  unmount();
  const host = document.createElement('div');
  host.id = PRINT_ROOT_ID;
  document.body.appendChild(host);
  const root = createRoot(host);
  flushSync(() =>
    root.render(
      <>
        <style>{pageCss}</style>
        {render()}
      </>,
    ),
  );

  let timer: ReturnType<typeof setTimeout> | undefined;
  const onAfterPrint = () => {
    if (mounted?.host === host) unmount();
  };
  const m: Mounted = {
    root,
    host,
    dispose: () => {
      clearTimeout(timer);
      window.removeEventListener('afterprint', onAfterPrint);
    },
  };
  mounted = m;
  // Nghe trước khi gọi in: `window.print()` của trình duyệt chặn và phát `afterprint` ngay trong
  // lúc gọi.
  window.addEventListener('afterprint', onAfterPrint);

  // Hai khung hình để trình duyệt tính xong bố cục và tải font trước khi chụp trang in.
  await frame();
  await frame();
  try {
    await printPage();
  } catch (e) {
    if (mounted === m) unmount();
    throw e;
  }
  if (mounted === m) timer = setTimeout(onAfterPrint, PRINT_CLEANUP_MS);
}
