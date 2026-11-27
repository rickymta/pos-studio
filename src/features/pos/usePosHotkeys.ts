import { useEffect, useRef } from 'react';

export interface PosHotkeyHandlers {
  /** F2 */
  searchProduct: () => void;
  /** F3 */
  searchCustomer: () => void;
  /** F4 */
  invoiceDiscount: () => void;
  /** F9 */
  pay: () => void;
  /** Ctrl+T */
  newTab: () => void;
  /** Ctrl+1…9 */
  switchTab: (n: number) => void;
  /** ↑ (−1) / ↓ (+1) */
  moveSelection: (delta: number) => void;
  /** Delete */
  deleteSelected: () => void;
  /** Esc khi không có hộp thoại và ô đang focus không tự xử lý Esc. */
  escape: () => void;
}

function isEditable(t: EventTarget | null): boolean {
  return (
    t instanceof HTMLInputElement ||
    t instanceof HTMLTextAreaElement ||
    t instanceof HTMLSelectElement ||
    (t instanceof HTMLElement && t.isContentEditable)
  );
}

/**
 * Phím tắt màn bán hàng, nghe ở `window` (pha bubble, sau handler của các ô).
 * - F2/F3/F4/F9, Ctrl+T, Ctrl+1…9: luôn chạy (kể cả khi đang gõ trong ô).
 * - ↑ ↓ Delete: chỉ khi không đang gõ trong ô, hoặc đang ở ô tìm hàng (`navTarget`) còn trống.
 * - Esc: khi ô đang focus không tự xử lý (ô tìm còn chữ thì ô tự xoá chữ).
 * Ô nào đã tự xử lý phím (`preventDefault`) thì bỏ qua.
 * `enabled = false` khi đang mở hộp thoại: hộp thoại tự lo Esc / Enter.
 */
export function usePosHotkeys(
  handlers: PosHotkeyHandlers,
  opts: { enabled: boolean; navTarget?: () => HTMLElement | null },
) {
  const ref = useRef({ handlers, navTarget: opts.navTarget });
  useEffect(() => {
    ref.current = { handlers, navTarget: opts.navTarget };
  });
  const { enabled } = opts;

  useEffect(() => {
    if (!enabled) return;
    function onKeyDown(e: KeyboardEvent) {
      const h = ref.current.handlers;
      const fkeys: Record<string, () => void> = {
        F2: h.searchProduct,
        F3: h.searchCustomer,
        F4: h.invoiceDiscount,
        F9: h.pay,
      };
      const f = fkeys[e.key];
      if (f && !e.ctrlKey && !e.altKey && !e.metaKey) {
        e.preventDefault();
        f();
        return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.altKey) {
        if (e.key === 't' || e.key === 'T') {
          e.preventDefault();
          h.newTab();
          return;
        }
        if (/^[1-9]$/.test(e.key)) {
          e.preventDefault();
          h.switchTab(Number(e.key));
          return;
        }
      }
      if (e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey) return;
      if (e.key === 'Escape') {
        h.escape();
        return;
      }
      const nav = ref.current.navTarget?.() ?? null;
      const free =
        !isEditable(e.target) ||
        (e.target === nav && e.target instanceof HTMLInputElement && e.target.value === '');
      if (!free) return;
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        h.moveSelection(e.key === 'ArrowDown' ? 1 : -1);
      } else if (e.key === 'Delete') {
        e.preventDefault();
        h.deleteSelected();
      }
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [enabled]);
}
