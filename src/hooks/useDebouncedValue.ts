import { useEffect, useState } from 'react';

/** Giá trị trễ `ms` mili giây sau lần đổi cuối (dùng cho ô tìm kiếm). */
export function useDebouncedValue<T>(value: T, ms: number): T {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => {
    const id = setTimeout(() => setDebounced(value), ms);
    return () => clearTimeout(id);
  }, [value, ms]);
  return debounced;
}
