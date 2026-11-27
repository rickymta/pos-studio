import { X } from 'lucide-react';
import { Dialog } from 'radix-ui';
import type { KeyboardEvent, ReactNode } from 'react';
import { vi } from '@/locales/vi';

export interface BottomSheetProps {
  open: boolean;
  /** Gọi khi người dùng muốn đóng (Esc / Back, bấm nền, nút ×). */
  onClose: () => void;
  title: string;
  children: ReactNode;
  footer?: ReactNode;
  onKeyDown?: (e: KeyboardEvent<HTMLDivElement>) => void;
}

/**
 * Hộp thoại trượt lên từ đáy màn hình, rộng hết chiều ngang (màn hẹp / điện thoại). Nội dung cuộn
 * được, chân hộp chừa vùng an toàn của máy có "tai thỏ" / thanh điều hướng.
 */
export function BottomSheet({
  open,
  onClose,
  title,
  children,
  footer,
  onKeyDown,
}: BottomSheetProps) {
  return (
    <Dialog.Root open={open} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-slate-900/40" />
        <Dialog.Content
          data-sheet=""
          aria-describedby={undefined}
          onKeyDown={onKeyDown}
          className="fixed inset-x-0 bottom-0 z-50 flex max-h-[90dvh] w-full flex-col rounded-t-2xl bg-white shadow-xl"
        >
          <div className="flex items-center justify-between border-b border-slate-200 py-2 pr-2 pl-4">
            <Dialog.Title className="text-base font-semibold">{title}</Dialog.Title>
            <Dialog.Close
              aria-label={vi.catalog.common.close}
              className="flex h-11 w-11 items-center justify-center rounded text-slate-500 hover:bg-slate-100"
            >
              <X size={20} />
            </Dialog.Close>
          </div>
          <div className="min-h-0 flex-1 overflow-auto px-4 py-3">{children}</div>
          {footer && (
            <div className="flex flex-wrap justify-end gap-2 border-t border-slate-200 px-4 pt-3 pb-[max(0.75rem,env(safe-area-inset-bottom))]">
              {footer}
            </div>
          )}
          {!footer && <div className="pb-safe" />}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
