import { renderHook } from '@testing-library/react';
import { useBarcodeScanner } from './useBarcodeScanner';

function press(key: string, init: KeyboardEventInit = {}) {
  const ev = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init });
  window.dispatchEvent(ev);
  return ev;
}

function typeCode(code: string, gapMs: number) {
  for (const ch of code) {
    press(ch);
    vi.advanceTimersByTime(gapMs);
  }
}

describe('useBarcodeScanner', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("chuỗi nhanh + Enter gọi onScan('8935049500469')", () => {
    const onScan = vi.fn();
    renderHook(() => useBarcodeScanner(onScan));
    typeCode('8935049500469', 10);
    const enter = press('Enter');
    expect(onScan).toHaveBeenCalledTimes(1);
    expect(onScan).toHaveBeenCalledWith('8935049500469');
    expect(enter.defaultPrevented).toBe(true);
  });

  it('gõ chậm (gap 120ms) không gọi onScan', () => {
    const onScan = vi.fn();
    renderHook(() => useBarcodeScanner(onScan));
    typeCode('8935049500469', 120);
    const enter = press('Enter');
    expect(onScan).not.toHaveBeenCalled();
    expect(enter.defaultPrevented).toBe(false);
  });

  it('chuỗi ngắn hơn minLength không gọi onScan', () => {
    const onScan = vi.fn();
    renderHook(() => useBarcodeScanner(onScan));
    typeCode('12345', 10);
    press('Enter');
    expect(onScan).not.toHaveBeenCalled();
  });

  it('xoá chuỗi quét khỏi ô input đang focus', () => {
    const onScan = vi.fn();
    renderHook(() => useBarcodeScanner(onScan));
    const input = document.createElement('input');
    document.body.appendChild(input);
    input.focus();
    input.value = 'ab';
    for (const ch of '8935049500469') {
      input.value += ch;
      input.dispatchEvent(new KeyboardEvent('keydown', { key: ch, bubbles: true }));
      vi.advanceTimersByTime(10);
    }
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(onScan).toHaveBeenCalledWith('8935049500469');
    expect(input.value).toBe('ab');
    input.remove();
  });

  it('enabled=false thì không lắng nghe', () => {
    const onScan = vi.fn();
    renderHook(() => useBarcodeScanner(onScan, { enabled: false }));
    typeCode('8935049500469', 10);
    press('Enter');
    expect(onScan).not.toHaveBeenCalled();
  });
});
