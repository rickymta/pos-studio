import { X } from 'lucide-react';
import { Toast } from 'radix-ui';
import { useToasts } from '@/lib/toast';
import { vi } from '@/locales/vi';

/** Hiển thị các thông báo từ `toast.success/error`. Đặt một lần trong Layout. */
export function Toaster() {
  const items = useToasts((s) => s.items);
  const dismiss = useToasts((s) => s.dismiss);
  return (
    <Toast.Provider swipeDirection="right" duration={5000}>
      {items.map((t) => (
        <Toast.Root
          key={t.id}
          type={t.kind === 'error' ? 'foreground' : 'background'}
          onOpenChange={(open) => {
            if (!open) dismiss(t.id);
          }}
          className={`flex items-start gap-3 rounded border px-4 py-3 shadow-lg ${
            t.kind === 'error'
              ? 'border-red-200 bg-red-50 text-red-800'
              : 'border-emerald-200 bg-emerald-50 text-emerald-800'
          }`}
        >
          <Toast.Description className="flex-1">{t.message}</Toast.Description>
          {t.action && (
            <Toast.Action
              altText={t.action.label}
              onClick={t.action.onClick}
              className="shrink-0 rounded border border-current px-2 py-0.5 text-sm font-medium hover:bg-white/60"
            >
              {t.action.label}
            </Toast.Action>
          )}
          <Toast.Close
            aria-label={vi.catalog.common.close}
            className="opacity-60 hover:opacity-100"
          >
            <X size={14} />
          </Toast.Close>
        </Toast.Root>
      ))}
      <Toast.Viewport className="fixed top-[calc(env(safe-area-inset-top)+3.5rem)] right-4 z-[100] sm:top-auto sm:bottom-4 flex w-96 max-w-[calc(100vw-2rem)] flex-col gap-2 outline-none" />
    </Toast.Provider>
  );
}
