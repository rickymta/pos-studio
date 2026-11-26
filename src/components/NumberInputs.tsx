import { useState } from 'react';
import { formatVnd, parseVnd } from '@/lib/format';
import { inputCls, inputErrCls } from './styles';

interface BaseProps {
  disabled?: boolean;
  invalid?: boolean;
  'aria-label'?: string;
  title?: string;
  className?: string;
}

/** Ô nhập tiền VND: gõ `1234000` hay `1.234.000` đều được; hiển thị có dấu chấm khi rời ô. */
export function MoneyInput({
  value,
  onChange,
  invalid,
  className,
  ...rest
}: BaseProps & { value: number; onChange: (n: number) => void }) {
  const [text, setText] = useState<string | null>(null);
  const shown = text ?? formatVnd(value).replace(/đ$/, '');
  return (
    <input
      {...rest}
      inputMode="numeric"
      value={shown}
      onFocus={(e) => {
        setText(String(value));
        e.currentTarget.select();
      }}
      onChange={(e) => {
        setText(e.target.value);
        if (e.target.value.trim() === '') onChange(0);
        else {
          const n = parseVnd(e.target.value);
          if (n !== null) onChange(n);
        }
      }}
      onBlur={() => setText(null)}
      className={`${inputCls} text-right ${invalid ? inputErrCls : ''} ${className ?? ''}`}
    />
  );
}

function toText(milli: number): string {
  const whole = Math.floor(milli / 1000);
  const frac = String(milli % 1000)
    .padStart(3, '0')
    .replace(/0+$/, '');
  return frac ? `${whole},${frac}` : String(whole);
}

/** Ô nhập số lượng thập phân (tối đa 3 chữ số lẻ) lưu theo phần nghìn: `0,5` ↔ 500. */
export function MilliInput({
  value,
  onChange,
  invalid,
  className,
  ...rest
}: BaseProps & { value: number; onChange: (milli: number) => void }) {
  const [text, setText] = useState<string | null>(null);
  return (
    <input
      {...rest}
      inputMode="decimal"
      value={text ?? toText(value)}
      onFocus={(e) => {
        setText(toText(value));
        e.currentTarget.select();
      }}
      onChange={(e) => {
        const raw = e.target.value;
        if (!/^\d*([.,]\d{0,3})?$/.test(raw)) return;
        setText(raw);
        const n = raw === '' || raw === ',' || raw === '.' ? 0 : Number(raw.replace(',', '.'));
        onChange(Math.round(n * 1000));
      }}
      onBlur={() => setText(null)}
      className={`${inputCls} text-right ${invalid ? inputErrCls : ''} ${className ?? ''}`}
    />
  );
}
