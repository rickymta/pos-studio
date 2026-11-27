import { useSyncExternalStore } from 'react';

function query(q: string): MediaQueryList | null {
  return typeof window !== 'undefined' && typeof window.matchMedia === 'function'
    ? window.matchMedia(q)
    : null;
}

/** `true` khi media query khớp; môi trường không có `matchMedia` (jsdom) luôn `false`. */
export function useMediaQuery(q: string): boolean {
  return useSyncExternalStore(
    (onChange) => {
      const mql = query(q);
      mql?.addEventListener('change', onChange);
      return () => mql?.removeEventListener('change', onChange);
    },
    () => query(q)?.matches ?? false,
    () => false,
  );
}

/** Màn hẹp (< 640 px, dưới mốc `sm` của Tailwind): hộp thoại thành bottom sheet. */
export const NARROW_QUERY = '(max-width: 639.98px)';

export function useIsNarrow(): boolean {
  return useMediaQuery(NARROW_QUERY);
}
