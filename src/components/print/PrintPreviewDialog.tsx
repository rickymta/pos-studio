// Hộp xem trước phiếu A4 (phiếu chốt ca, phiếu nhập): trang trắng rộng như vùng in của A4 (lề
// 12 mm), nút In gọi lại đúng hàm in của nơi mở hộp.
import { Printer } from 'lucide-react';
import type { ReactNode } from 'react';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary } from '@/components/styles';
import { canPrintPage } from '@/lib/native';
import { vi } from '@/locales/vi';

export function PrintPreviewDialog({
  name,
  onClose,
  onPrint,
  printing = false,
  children,
}: {
  /** Tên phiếu, hiện trên tiêu đề hộp. */
  name: string;
  onClose: () => void;
  onPrint: () => void;
  printing?: boolean;
  children: ReactNode;
}) {
  const t = vi.print;
  return (
    <Modal
      open
      onClose={onClose}
      title={t.previewTitle(name)}
      widthClass="w-[60rem]"
      footer={
        <>
          <button type="button" className={btnSecondary} onClick={onClose}>
            {vi.catalog.common.close}
          </button>
          {canPrintPage() && (
            <button
              type="button"
              className={`${btnPrimary} inline-flex items-center gap-1`}
              disabled={printing}
              onClick={onPrint}
            >
              <Printer size={14} />
              {printing ? t.printing : t.print}
            </button>
          )}
        </>
      }
    >
      <section aria-label={t.preview} className="-mx-5 -my-4 bg-slate-200 p-4">
        <div className="mx-auto w-[186mm] max-w-full bg-white p-[6mm] shadow">{children}</div>
      </section>
    </Modal>
  );
}
