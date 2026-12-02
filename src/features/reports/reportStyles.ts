// Lớp CSS dùng chung cho bảng báo cáo.
export const th = 'px-2 py-1.5 text-left font-medium text-slate-600 whitespace-nowrap';
export const thr = 'px-2 py-1.5 text-right font-medium text-slate-600 whitespace-nowrap';
export const td = 'px-2 py-1.5 whitespace-nowrap';
/** Ô tên dài (hàng hoá): được xuống dòng. */
export const tdName = 'px-2 py-1.5 min-w-48';
export const tdr = 'px-2 py-1.5 text-right whitespace-nowrap';
/** Số âm màu đỏ. */
export const negCls = (n: number) => (n < 0 ? 'text-red-600' : '');
