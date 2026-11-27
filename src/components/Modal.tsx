import { X } from 'lucide-react';
import { Dialog } from 'radix-ui';
import type { KeyboardEvent, ReactNode } from 'react';
import { useIsNarrow } from '@/hooks/useMediaQuery';
import { vi } from '@/locales/vi';
import { BottomSheet } from './mobile/BottomSheet';

interface ModalProps {
  open: boolean;
  /** Gọi khi người dùng muốn đóng (Esc, bấm nền, nút ×); nơi gọi quyết định có đóng thật không. */
  onClose: () => void;
  title: string;
  children: ReactNode;
  footer?: ReactNode;
  widthClass?: string;
  onKeyDown?: (e: KeyboardEvent<HTMLDivElement>) => void;
}

export function Modal({
  open,
  onClose,
  title,
  children,
  footer,
  widthClass = 'w-[32rem]',
  onKeyDown,
}: ModalProps) {
  // Màn hẹp (< 640 px, điện thoại): bottom sheet rộng hết chiều ngang thay cho hộp giữa màn.
  const narrow = useIsNarrow();
  if (narrow) {
    return (
      <BottomSheet
        open={open}
        onClose={onClose}
        title={title}
        footer={footer}
        onKeyDown={onKeyDown}
      >
        {children}
      </BottomSheet>
    );
  }
  return (
    <Dialog.Root open={open} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-slate-900/40" />
        <Dialog.Content
          aria-describedby={undefined}
          onKeyDown={onKeyDown}
          className={`fixed top-1/2 left-1/2 z-50 flex max-h-[90vh] max-w-[95vw] -translate-x-1/2 -translate-y-1/2 flex-col rounded-lg bg-white shadow-xl ${widthClass}`}
        >
          <div className="flex items-center justify-between border-b border-slate-200 px-5 py-3">
            <Dialog.Title className="text-base font-semibold">{title}</Dialog.Title>
            <Dialog.Close
              aria-label={vi.catalog.common.close}
              className="rounded p-1 text-slate-500 hover:bg-slate-100"
            >
              <X size={16} />
            </Dialog.Close>
          </div>
          <div className="min-h-0 flex-1 overflow-auto px-5 py-4">{children}</div>
          {footer && (
            <div className="flex justify-end gap-2 border-t border-slate-200 px-5 py-3">
              {footer}
            </div>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
