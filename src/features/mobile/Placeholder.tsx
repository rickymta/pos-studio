import { MobilePage } from '@/app/MobileLayout';
import { vi } from '@/locales/vi';

/** Màn tạm cho việc chưa làm xong trong M5 (kiểm kho, ảnh sản phẩm). */
export function Placeholder() {
  return (
    <MobilePage>
      <p className="rounded-lg bg-white p-4 text-slate-500 shadow-sm">{vi.mobile.placeholder}</p>
    </MobilePage>
  );
}
