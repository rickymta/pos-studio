import { X } from 'lucide-react';
import { Dialog } from 'radix-ui';
import type { ReactNode } from 'react';
import { vi } from '@/locales/vi';

interface DrawerProps {
  open: boolean;
  onClose: () => void;
  title: string;
  children: ReactNode;
  widthClass?: string;
}

/** Ngăn chi tiết trượt từ cạnh phải (dạng hộp thoại: Esc / bấm nền để đóng). */
export function Drawer({ open, onClose, title, children, widthClass = 'w-[40rem]' }: DrawerProps) {
  return (
    <Dialog.Root open={open} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-slate-900/30" />
        <Dialog.Content
          aria-describedby={undefined}
          className={`fixed top-0 right-0 z-50 flex h-full max-w-[95vw] flex-col bg-white shadow-xl ${widthClass}`}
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
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
