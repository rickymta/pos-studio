import { errorMessage } from '@/lib/api/errors';
import type { ApiClient } from '@/lib/api/client';
import { canPrint, openCashDrawer, printReceipt } from '@/lib/native';
import type { PrinterConfig, ReceiptData } from '@/lib/native';
import { vi } from '@/locales/vi';

export interface PrintInvoiceOptions {
  /** In tự động sau thanh toán: chỉ in khi cấu hình bật `auto_print`. */
  auto?: boolean;
  /** Hoá đơn có thu tiền mặt: mở ngăn kéo nếu cấu hình bật `open_drawer`. */
  cashPaid?: boolean;
  /** Cấu hình máy in đã có; vắng thì lấy `GET /settings/printer` của thiết bị này. */
  config?: PrinterConfig;
}

/**
 * - `printed`: đã gửi lệnh in;
 * - `drawer`: không in (tắt tự in) nhưng đã mở ngăn kéo;
 * - `skipped`: tắt tự in;
 * - `not_configured`: thiết bị chưa cài máy in;
 * - `unavailable`: không chạy trong ứng dụng desktop (trình duyệt).
 */
export type PrintOutcome = 'printed' | 'drawer' | 'skipped' | 'not_configured' | 'unavailable';

/**
 * In hoá đơn `id` theo cấu hình máy in của thiết bị (dùng chung cho màn bán hàng và trang hoá
 * đơn). Ngoài ứng dụng desktop thì không làm gì (`unavailable`), không ném lỗi. Lỗi máy in ném
 * chuỗi mã lỗi (xem [`printErrorMessage`]).
 */
export async function printInvoice(
  api: ApiClient,
  id: string,
  opts: PrintInvoiceOptions = {},
): Promise<PrintOutcome> {
  if (!canPrint()) return 'unavailable';
  const config = opts.config ?? (await api.get<PrinterConfig>('/api/v1/settings/printer'));
  if (config.kind === 'none') return 'not_configured';
  const drawer = Boolean(opts.cashPaid) && config.open_drawer;
  if (opts.auto && !config.auto_print) {
    if (!drawer) return 'skipped';
    await openCashDrawer(config);
    return 'drawer';
  }
  const receipt = await api.get<ReceiptData>(`/api/v1/invoices/${encodeURIComponent(id)}/receipt`);
  await printReceipt(receipt, config, drawer);
  return 'printed';
}

/** Thông báo cho lỗi in: mã lỗi của lệnh in (chuỗi) hoặc lỗi API. */
export function printErrorMessage(e: unknown): string {
  if (typeof e === 'string') {
    const m = (vi.print.errors as Record<string, string>)[e];
    return m ?? vi.print.errors.PRINT_FAILED;
  }
  return errorMessage(e);
}
