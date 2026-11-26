import type { ReactNode } from 'react';

interface FieldProps {
  label: string;
  error?: string;
  hint?: string;
  children: ReactNode;
  className?: string;
}

/** Nhãn + ô nhập + dòng lỗi. Nhãn bao quanh ô nhập nên không cần `htmlFor`. */
export function Field({ label, error, hint, children, className }: FieldProps) {
  return (
    <label className={`block ${className ?? ''}`}>
      <span className="mb-1 block text-slate-600">{label}</span>
      {children}
      {error ? (
        <span role="alert" className="mt-1 block text-red-600">
          {error}
        </span>
      ) : (
        hint && <span className="mt-1 block text-slate-400">{hint}</span>
      )}
    </label>
  );
}
