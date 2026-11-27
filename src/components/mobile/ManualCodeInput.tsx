import { useState } from 'react';
import type { FormEvent } from 'react';
import { looksLikePairQr } from '@/lib/scanner/pairQr';
import { vi } from '@/locales/vi';

export interface ManualCodeInputProps {
  /** Mã vạch gõ / dán vào (đã bỏ khoảng trắng hai đầu). */
  onCode: (code: string) => unknown;
  /** Chuỗi `posstudio://…` (QR ghép nối dán vào, A9). Không có thì chuỗi đó đi qua `onCode`. */
  onQr?: (text: string) => unknown;
  label?: string;
  placeholder?: string;
  submitLabel?: string;
  disabled?: boolean;
  autoFocus?: boolean;
  /** Bàn phím ảo: mặc định số (mã vạch EAN / UPC). */
  inputMode?: 'numeric' | 'text' | 'url';
  /** Xoá ô sau khi gửi (mặc định có; ô địa chỉ giữ lại để sửa khi sai). */
  clearOnSubmit?: boolean;
}

/**
 * Ô nhập mã bằng tay, luôn có cạnh camera (spec 13: camera đọc chậm / không có camera): chữ lớn,
 * Enter hoặc nút "Thêm" gửi mã rồi xoá ô.
 */
export function ManualCodeInput({
  onCode,
  onQr,
  label = vi.scanner.manualLabel,
  placeholder = vi.scanner.manualPlaceholder,
  submitLabel = vi.scanner.add,
  disabled = false,
  autoFocus = false,
  inputMode = 'numeric',
  clearOnSubmit = true,
}: ManualCodeInputProps) {
  const [value, setValue] = useState('');

  function submit(e: FormEvent) {
    e.preventDefault();
    const text = value.trim();
    if (!text || disabled) return;
    // Chuỗi QR (có mã ghép nối) luôn được xoá khỏi ô sau khi đọc.
    const qr = onQr !== undefined && looksLikePairQr(text);
    if (clearOnSubmit || qr) setValue('');
    if (qr) onQr(text);
    else onCode(text);
  }

  return (
    <form onSubmit={submit} className="flex gap-2">
      <input
        aria-label={label}
        className="min-h-11 min-w-0 flex-1 rounded-lg border border-slate-300 bg-white px-3 text-lg outline-none focus:border-blue-500 focus:ring-1 focus:ring-blue-500 disabled:bg-slate-100"
        inputMode={inputMode}
        enterKeyHint="go"
        autoComplete="off"
        autoCorrect="off"
        autoCapitalize="off"
        spellCheck={false}
        autoFocus={autoFocus}
        placeholder={placeholder}
        disabled={disabled}
        value={value}
        onChange={(e) => setValue(e.target.value)}
      />
      <button
        type="submit"
        disabled={disabled || !value.trim()}
        className="min-h-11 shrink-0 rounded-lg bg-blue-600 px-4 font-medium text-white hover:bg-blue-700 disabled:opacity-50"
      >
        {submitLabel}
      </button>
    </form>
  );
}
