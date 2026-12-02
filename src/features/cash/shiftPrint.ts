// In phiếu chốt ca (T20): nhiệt qua `pos-print` theo máy in của thiết bị (S11), hoặc A4 qua hộp
// thoại in của hệ điều hành (`printDocument`). Số liệu lấy từ `GET /shifts/{id}/summary`.
import { createElement } from 'react';
import { A4_PAGE_CSS, printDocument } from '@/components/print/PrintRoot';
import { printErrorMessage } from '@/features/pos/printing';
import type { ApiClient } from '@/lib/api/client';
import { canPrint, printShiftClose } from '@/lib/native';
import type { PrinterConfig, ShiftSummary } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { ShiftCloseSheet } from './ShiftCloseSheet';

export type ShiftPrintMode = 'thermal' | 'a4';

/**
 * - `printed`: đã gửi lệnh in (A4: hộp thoại in đã đóng / lệnh in đã trả về);
 * - `not_configured`: in nhiệt mà thiết bị chưa chọn máy in;
 * - `unavailable`: in nhiệt ngoài ứng dụng desktop.
 */
export type ShiftPrintOutcome = 'printed' | 'not_configured' | 'unavailable';

export function fetchShiftSummary(api: ApiClient, id: string): Promise<ShiftSummary> {
  return api.get<ShiftSummary>(`/api/v1/shifts/${encodeURIComponent(id)}/summary`);
}

/** In A4 phiếu chốt ca đã có số liệu. */
export function printShiftSheet(summary: ShiftSummary): Promise<void> {
  return printDocument({
    pageCss: A4_PAGE_CSS,
    render: () => createElement(ShiftCloseSheet, { summary }),
  });
}

/**
 * In phiếu chốt ca `id`. Lỗi API ném lỗi API, lỗi máy in ném chuỗi mã lỗi (như `printInvoice`).
 */
export async function printShiftSummary(
  api: ApiClient,
  id: string,
  mode: ShiftPrintMode,
): Promise<ShiftPrintOutcome> {
  if (mode === 'thermal' && !canPrint()) return 'unavailable';
  const summary = await fetchShiftSummary(api, id);
  if (mode === 'a4') {
    await printShiftSheet(summary);
    return 'printed';
  }
  const config = await api.get<PrinterConfig>('/api/v1/settings/printer');
  if (config.kind === 'none') return 'not_configured';
  await printShiftClose(summary, config);
  return 'printed';
}

/**
 * Như `printShiftSummary` nhưng báo kết quả bằng thông báo: in nhiệt mà chưa có máy in (hoặc
 * không in nhiệt được) → thông báo kèm nút "In A4". Không ném lỗi.
 */
export async function printShiftWithToast(
  api: ApiClient,
  id: string,
  mode: ShiftPrintMode,
): Promise<ShiftPrintOutcome | 'failed'> {
  const t = vi.cash.print;
  try {
    const out = await printShiftSummary(api, id, mode);
    if (out === 'printed' && mode === 'thermal') toast.success(t.printed);
    if (out !== 'printed') {
      const message = out === 'not_configured' ? t.noPrinter : vi.print.errors.PRINT_UNAVAILABLE;
      toast.error(message, {
        label: t.a4,
        onClick: () => void printShiftWithToast(api, id, 'a4'),
      });
    }
    return out;
  } catch (e) {
    toast.error(t.failed(printErrorMessage(e)));
    return 'failed';
  }
}
