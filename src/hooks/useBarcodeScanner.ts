import { useEffect, useRef } from 'react';

export interface BarcodeScannerOptions {
  /** Chuỗi ngắn hơn không được coi là quét. */
  minLength?: number;
  /** Khoảng cách tối đa giữa hai phím liên tiếp của máy quét (ms). */
  maxGapMs?: number;
  enabled?: boolean;
}

/** Xoá `code` ở cuối ô nhập (các ký tự máy quét đã gõ vào ô trước khi ta biết đó là quét). */
function stripFromField(el: EventTarget | null, code: string) {
  if (!(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement)) return;
  if (!el.value.endsWith(code)) return;
  const proto =
    el instanceof HTMLInputElement ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
  // Dùng setter gốc + sự kiện `input` để ô do React điều khiển cũng nhận giá trị mới.
  setter?.call(el, el.value.slice(0, -code.length));
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

/**
 * Nhận mã vạch từ máy quét giả lập bàn phím: chuỗi phím rất nhanh kết thúc bằng Enter.
 * Gõ tay chậm không bị coi là quét.
 */
export function useBarcodeScanner(
  onScan: (code: string) => void,
  opts: BarcodeScannerOptions = {},
) {
  const { minLength = 6, maxGapMs = 35, enabled = true } = opts;
  const onScanRef = useRef(onScan);
  useEffect(() => {
    onScanRef.current = onScan;
  });

  useEffect(() => {
    if (!enabled) return;
    let buffer = '';
    let last = 0;
    let firstTarget: EventTarget | null = null;

    function onKeyDown(e: KeyboardEvent) {
      if (e.ctrlKey || e.metaKey || e.altKey || e.isComposing) return;
      const now = Date.now();
      if (e.key === 'Enter') {
        const code = buffer;
        const fast = now - last <= maxGapMs;
        const target = firstTarget;
        buffer = '';
        firstTarget = null;
        if (code.length >= minLength && fast) {
          e.preventDefault();
          stripFromField(target, code);
          onScanRef.current(code);
        }
        return;
      }
      if (e.key.length !== 1) return; // Shift, Tab, mũi tên…: không ảnh hưởng chuỗi
      if (buffer === '' || now - last > maxGapMs) {
        buffer = '';
        firstTarget = e.target;
      }
      buffer += e.key;
      last = now;
    }

    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [minLength, maxGapMs, enabled]);
}
