import { beforeEach, describe, expect, it, vi } from 'vitest';

const tauri = vi.hoisted(() => ({
  isTauri: vi.fn(() => false),
  invoke: vi.fn(() => Promise.resolve(undefined as unknown)),
}));
vi.mock('@tauri-apps/api/core', () => tauri);

import {
  canPrint,
  listPrinters,
  openCashDrawer,
  printReceipt,
  printTest,
  receiptPreview,
} from './native';
import type { PrinterConfig, ReceiptData } from './native';

const receipt: ReceiptData = {
  store_name: 'Tạp hoá',
  store_address: '',
  store_phone: '',
  code: 'HD000001',
  created_at: '2026-11-28T07:05:00.000Z',
  cashier_name: 'Thu ngân',
  customer_name: null,
  customer_phone: null,
  lines: [
    {
      name: 'Nước suối',
      unit_name: 'chai',
      qty_milli: 2000,
      unit_price: 15000,
      discount: 0,
      line_total: 30000,
    },
  ],
  subtotal: 30000,
  discount: 0,
  total: 30000,
  paid_cash: 50000,
  paid_transfer: 0,
  change_amount: 20000,
  debt_amount: 0,
  footer: '',
  show_barcode: true,
  transfer_qr: null,
  cancelled: false,
};

const config: PrinterConfig = {
  kind: 'network',
  address: '192.168.1.50:9100',
  system_name: '',
  paper: 'mm80',
  auto_print: true,
  open_drawer: true,
  copies: 1,
};

describe('lệnh in', () => {
  beforeEach(() => {
    tauri.isTauri.mockReset();
    tauri.invoke.mockReset();
    tauri.invoke.mockResolvedValue(undefined);
  });

  it('ngoài Tauri: printReceipt reject PRINT_UNAVAILABLE, canPrint() false', async () => {
    tauri.isTauri.mockReturnValue(false);
    expect(canPrint()).toBe(false);
    await expect(printReceipt(receipt, config, true)).rejects.toBe('PRINT_UNAVAILABLE');
    await expect(printTest(config)).rejects.toBe('PRINT_UNAVAILABLE');
    await expect(openCashDrawer(config)).rejects.toBe('PRINT_UNAVAILABLE');
    await expect(listPrinters()).rejects.toBe('PRINT_UNAVAILABLE');
    await expect(receiptPreview(receipt, 'mm58')).rejects.toBe('PRINT_UNAVAILABLE');
    expect(tauri.invoke).not.toHaveBeenCalled();
  });

  it("trong Tauri (mock invoke): printReceipt gọi 'print_receipt' với receipt, config, openDrawer", async () => {
    tauri.isTauri.mockReturnValue(true);
    expect(canPrint()).toBe(true);
    await printReceipt(receipt, config, true);
    expect(tauri.invoke).toHaveBeenCalledWith('print_receipt', {
      receipt,
      config,
      openDrawer: true,
    });

    await printTest(config);
    expect(tauri.invoke).toHaveBeenLastCalledWith('print_test', { config });
    await openCashDrawer(config);
    expect(tauri.invoke).toHaveBeenLastCalledWith('open_cash_drawer', { config });
    tauri.invoke.mockResolvedValueOnce(['XP-80C']);
    await expect(listPrinters()).resolves.toEqual(['XP-80C']);
    expect(tauri.invoke).toHaveBeenLastCalledWith('list_printers', undefined);
    tauri.invoke.mockResolvedValueOnce('iVBORw0KGgo=');
    await expect(receiptPreview(receipt, 'mm58')).resolves.toBe('iVBORw0KGgo=');
    expect(tauri.invoke).toHaveBeenLastCalledWith('receipt_preview', { receipt, paper: 'mm58' });
  });

  it('lỗi từ lệnh Tauri (mã lỗi) được trả nguyên cho giao diện', async () => {
    tauri.isTauri.mockReturnValue(true);
    tauri.invoke.mockRejectedValueOnce('PRINTER_UNREACHABLE');
    await expect(printReceipt(receipt, config, false)).rejects.toBe('PRINTER_UNREACHABLE');
  });
});
