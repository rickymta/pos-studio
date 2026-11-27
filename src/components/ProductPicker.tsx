import { useQuery } from '@tanstack/react-query';
import { Search } from 'lucide-react';
import { useId, useState } from 'react';
import type { KeyboardEvent, Ref } from 'react';
import { useBarcodeScanner } from '@/hooks/useBarcodeScanner';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { ApiError, errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { inputCls } from './styles';

type ProductPage = components['schemas']['ProductPage'];
type BarcodeHit = components['schemas']['BarcodeHitDto'];

/** Hàng được chọn; `unit_id` có khi chọn qua mã vạch (mã gắn với một đơn vị). */
export interface PickHit {
  product_id: string;
  unit_id?: string;
}

interface ProductPickerProps {
  onPick: (hit: PickHit) => void;
  /** `sale`: màn bán hàng; mã gõ tay + Enter cũng chuyển thẳng cho `onScan` (mã cân không có
   *  trong bảng mã vạch). */
  mode: 'purchase' | 'stocktake' | 'sale' | 'lookup';
  /**
   * Có thì mã quét được chuyển thẳng cho nơi gọi (vd. `POST .../scans`), không tự tra mã.
   * Trả `false` (có thể qua Promise) nghĩa là mã không có: ô tìm báo "không tìm thấy" hoặc chọn
   * gợi ý đang hiện.
   */
  onScan?: (code: string) => void | boolean | Promise<boolean>;
  /** Tắt cả ô tìm lẫn bộ nghe máy quét (vd. khi đang mở hộp thoại). */
  disabled?: boolean;
  inputRef?: Ref<HTMLInputElement>;
  className?: string;
  /** `lg`: ô và dòng gợi ý cao hơn cho màn cảm ứng (điện thoại). Mặc định `md`. */
  size?: 'md' | 'lg';
  /**
   * Nghe máy quét giả lập bàn phím (mặc định có). Tắt khi màn đã có bộ nghe riêng (vd. `ScanBar`
   * của điện thoại), để một lần quét không bị xử lý hai lần.
   */
  scanner?: boolean;
}

const LIMIT = 20;
/** Chuỗi toàn số dài 8–14 ký tự (EAN-8, UPC, EAN-13, GTIN-14): coi là mã vạch khi nhấn Enter. */
const BARCODE_RE = /^\d{8,14}$/;

/** Ô tìm / quét hàng dùng chung: gợi ý theo tên/mã/mã vạch, điều khiển bằng ↑ ↓ Enter, Esc. */
export function ProductPicker({
  onPick,
  mode,
  onScan,
  disabled,
  inputRef,
  className,
  size = 'md',
  scanner = true,
}: ProductPickerProps) {
  const lg = size === 'lg';
  const api = useApi();
  const listId = useId();
  const [text, setText] = useState('');
  const [active, setActive] = useState(0);
  const [open, setOpen] = useState(false);
  const q = useDebouncedValue(text.trim(), 250);

  const search = useQuery({
    queryKey: ['product-picker', q],
    queryFn: () => api.get<ProductPage>('/api/v1/products', { q, active: true, limit: LIMIT }),
    enabled: q !== '' && !disabled,
    staleTime: 10_000,
  });
  // Kết quả cũ (của chuỗi trước) không hiện khi chuỗi đã đổi.
  const items = q !== '' && q === text.trim() ? (search.data?.items ?? []) : [];
  const shown = open && text.trim() !== '';
  const idx = Math.min(active, Math.max(items.length - 1, 0));

  function reset() {
    setText('');
    setActive(0);
    setOpen(false);
  }

  function pick(hit: PickHit) {
    reset();
    onPick(hit);
  }

  async function lookup(code: string) {
    if (onScan) {
      if ((await onScan(code)) === false) toast.error(vi.productPicker.barcodeNotFound(code));
      return;
    }
    try {
      const hit = await api.get<BarcodeHit>(`/api/v1/barcodes/${encodeURIComponent(code)}`);
      onPick({ product_id: hit.product_id, unit_id: hit.unit_id });
    } catch (e) {
      if (e instanceof ApiError && e.code === 'NOT_FOUND')
        toast.error(vi.productPicker.barcodeNotFound(code));
      else toast.error(errorMessage(e));
    }
  }

  /**
   * Enter trên chuỗi trông như mã vạch (gõ tay hoặc dán): tra mã như khi quét để lấy đúng đơn vị
   * của mã; mã không có trong hệ thống thì mới chọn gợi ý (mã hàng có thể toàn số).
   */
  async function enterCode(code: string, fallback: PickHit | undefined) {
    reset();
    if (mode === 'sale' && onScan) {
      if ((await onScan(code)) !== false) return;
      if (fallback) onPick(fallback);
      else toast.error(vi.productPicker.barcodeNotFound(code));
      return;
    }
    try {
      const hit = await api.get<BarcodeHit>(`/api/v1/barcodes/${encodeURIComponent(code)}`);
      if (onScan) onScan(code);
      else onPick({ product_id: hit.product_id, unit_id: hit.unit_id });
    } catch (e) {
      if (!(e instanceof ApiError && e.code === 'NOT_FOUND')) toast.error(errorMessage(e));
      else if (fallback) onPick(fallback);
      else toast.error(vi.productPicker.barcodeNotFound(code));
    }
  }

  useBarcodeScanner(
    (code) => {
      reset();
      void lookup(code);
    },
    { enabled: !disabled && scanner },
  );

  function onKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    // Máy quét đã xử lý Enter này (bộ nghe chạy ở pha capture của window).
    if (e.nativeEvent.defaultPrevented) return;
    // Ô trống: ↑ ↓ để nơi dùng (vd. chọn dòng hàng ở màn bán hàng).
    if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && text.trim() === '') return;
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setOpen(true);
      setActive(Math.min(idx + 1, Math.max(items.length - 1, 0)));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive(Math.max(idx - 1, 0));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const it = items[idx];
      const code = text.trim();
      if (BARCODE_RE.test(code))
        void enterCode(code, shown && it ? { product_id: it.id } : undefined);
      else if (shown && it) pick({ product_id: it.id });
    } else if (e.key === 'Escape' && text !== '') {
      e.preventDefault();
      e.stopPropagation();
      reset();
    }
  }

  const optionId = (i: number) => `${listId}-${i}`;
  return (
    <div className={`relative ${className ?? ''}`}>
      <Search
        size={lg ? 18 : 14}
        className={`absolute left-2.5 text-slate-400 ${lg ? 'top-3.5' : 'top-2.5'}`}
      />
      <input
        ref={inputRef}
        type="search"
        role="combobox"
        aria-label={vi.productPicker.label}
        aria-expanded={shown && items.length > 0}
        aria-controls={listId}
        aria-autocomplete="list"
        aria-activedescendant={shown && items.length > 0 ? optionId(idx) : undefined}
        placeholder={vi.productPicker[mode]}
        disabled={disabled}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          setActive(0);
          setOpen(true);
        }}
        onKeyDown={onKeyDown}
        onBlur={() => setOpen(false)}
        onFocus={() => setOpen(true)}
        className={`${inputCls} ${lg ? 'min-h-11 rounded-lg pl-9 text-base' : 'pl-8'}`}
      />
      {shown && (
        <div className="absolute z-30 mt-1 w-full overflow-hidden rounded border border-slate-200 bg-white shadow-lg">
          {items.length > 0 ? (
            <ul id={listId} role="listbox" aria-label={vi.productPicker.label}>
              {items.map((p, i) => (
                <li
                  key={p.id}
                  id={optionId(i)}
                  role="option"
                  aria-selected={i === idx}
                  // mousedown thay vì click: chọn trước khi ô tìm mất focus.
                  onMouseDown={(e) => {
                    e.preventDefault();
                    pick({ product_id: p.id });
                  }}
                  onMouseEnter={() => setActive(i)}
                  className={`flex cursor-pointer items-center gap-3 px-3 ${lg ? 'min-h-12 py-2.5' : 'py-2'} ${
                    i === idx ? 'bg-blue-50' : ''
                  }`}
                >
                  <span
                    className={`shrink-0 font-mono text-xs text-slate-500 ${lg ? 'w-20' : 'w-24'}`}
                  >
                    {p.sku}
                  </span>
                  <span className={lg ? 'min-w-0 flex-1 truncate text-base' : 'truncate'}>
                    {p.name}
                  </span>
                  <span className="ml-auto shrink-0 text-slate-400">{p.base_unit}</span>
                </li>
              ))}
            </ul>
          ) : (
            <p className="px-3 py-2 text-slate-500">
              {search.isFetching || q !== text.trim()
                ? vi.productPicker.searching
                : vi.productPicker.noResults}
            </p>
          )}
        </div>
      )}
    </div>
  );
}
