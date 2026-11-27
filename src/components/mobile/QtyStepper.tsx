import { Minus, Plus } from 'lucide-react';
import { MilliInput } from '@/components/NumberInputs';
import { vi } from '@/locales/vi';

export interface QtyStepperProps {
  /** Số lượng theo phần nghìn của đơn vị đang chọn. */
  value: number;
  onChange: (milli: number) => void;
  /** Bước của nút − / + (mặc định 1 đơn vị). */
  step?: number;
  /** Nút − không xuống dưới mức này (mặc định 0). */
  min?: number;
  /** Tên đơn vị hiện sau ô số. */
  unit?: string;
  label: string;
  disabled?: boolean;
  invalid?: boolean;
}

const btn =
  'flex h-12 w-12 shrink-0 items-center justify-center rounded-lg border border-slate-300 bg-white text-slate-700 active:bg-slate-100 disabled:opacity-40';

/** Ô số lượng cho màn cảm ứng: nút − / + lớn hai bên, gõ được số lẻ (tối đa 3 chữ số). */
export function QtyStepper({
  value,
  onChange,
  step = 1000,
  min = 0,
  unit,
  label,
  disabled = false,
  invalid = false,
}: QtyStepperProps) {
  return (
    <div className="flex items-center gap-2">
      <button
        type="button"
        aria-label={vi.mobile.qty.dec}
        disabled={disabled || value - step < min}
        onClick={() => onChange(Math.max(min, value - step))}
        className={btn}
      >
        <Minus size={20} />
      </button>
      <MilliInput
        aria-label={label}
        value={value}
        onChange={onChange}
        disabled={disabled}
        invalid={invalid}
        className="min-h-12 min-w-0 flex-1 rounded-lg text-lg font-medium"
      />
      <button
        type="button"
        aria-label={vi.mobile.qty.inc}
        disabled={disabled}
        onClick={() => onChange(value + step)}
        className={btn}
      >
        <Plus size={20} />
      </button>
      {unit && <span className="w-14 shrink-0 truncate text-base text-slate-600">{unit}</span>}
    </div>
  );
}
