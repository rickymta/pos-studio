import { beforeEach, describe, expect, it, vi } from 'vitest';

const tauri = vi.hoisted(() => ({
  isTauri: vi.fn(() => false),
  invoke: vi.fn(() => Promise.resolve(undefined as unknown)),
}));
vi.mock('@tauri-apps/api/core', () => tauri);
const events = vi.hoisted(() => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
vi.mock('@tauri-apps/api/event', () => events);

import {
  canPickFiles,
  checkUpdate,
  installUpdate,
  onUpdateProgress,
  pickBackupFile,
  pickFolder,
  saveFile,
  canDiscover,
  canPrint,
  canScanCamera,
  clearDeviceCredentials,
  currentPlatform,
  deviceHostname,
  discoverServers,
  forgetServer,
  getConnection,
  isClientMode,
  listPrinters,
  openCashDrawer,
  printPage,
  printReceipt,
  canPrintPage,
  printTest,
  receiptPreview,
  rediscoverServer,
  saveDeviceCredentials,
  setMode,
  wantsMobileUi,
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

describe('kết nối (trình duyệt, N15)', () => {
  beforeEach(() => {
    tauri.isTauri.mockReset();
    tauri.isTauri.mockReturnValue(false);
    tauri.invoke.mockReset();
    window.history.replaceState({}, '', '/');
  });

  it('native (trình duyệt): ?mode=counter → mode null; setMode counter lưu pos.devConnection; saveDeviceCredentials lưu pos.devCredentials; forgetServer xoá cả hai', async () => {
    // Mặc định: máy chính dùng VITE_API_URL, token thiết bị do session giữ.
    const main = await getConnection();
    expect(main.mode).toBe('main');
    expect(main.base_url).toBeTruthy();
    expect(main.device_token ?? null).toBeNull();

    window.history.replaceState({}, '', '/?mode=counter');
    expect((await getConnection()).mode).toBeNull();

    await expect(setMode('counter', 'abc')).rejects.toBe('INVALID_SERVER_URL');
    const counter = await setMode('counter', ' http://127.0.0.1:47615/ ');
    expect(counter).toMatchObject({ mode: 'counter', base_url: 'http://127.0.0.1:47615' });
    expect(JSON.parse(localStorage.getItem('pos.devConnection')!)).toEqual({
      mode: 'counter',
      server_url: 'http://127.0.0.1:47615',
    });
    // Đã chọn chế độ thì không còn phụ thuộc ?mode=counter.
    window.history.replaceState({}, '', '/');
    expect((await getConnection()).mode).toBe('counter');

    await saveDeviceCredentials('tok', 'dev-2', 'store-1');
    expect(JSON.parse(localStorage.getItem('pos.devCredentials')!)).toEqual({
      device_token: 'tok',
      device_id: 'dev-2',
      store_id: 'store-1',
    });
    expect(await getConnection()).toMatchObject({
      device_token: 'tok',
      device_id: 'dev-2',
      store_id: 'store-1',
    });

    await clearDeviceCredentials();
    expect(localStorage.getItem('pos.devCredentials')).toBeNull();
    expect((await getConnection()).mode).toBe('counter');

    await saveDeviceCredentials('tok', 'dev-2', 'store-1');
    const forgot = await forgetServer();
    expect(forgot.mode).toBeNull();
    expect(localStorage.getItem('pos.devConnection')).toBeNull();
    expect(localStorage.getItem('pos.devCredentials')).toBeNull();
    expect(tauri.invoke).not.toHaveBeenCalled();
  });

  it('trình duyệt không tìm được máy chính; tên thiết bị mặc định', async () => {
    expect(canDiscover()).toBe(false);
    await expect(discoverServers(3000)).resolves.toEqual([]);
    await expect(deviceHostname()).resolves.toBe('Quầy trên trình duyệt');
    expect((await rediscoverServer()).mode).toBe('main');
  });

  it('native: canPrint/canDiscover false khi platform android; ?mode=mobile → mode null, wantsMobileUi true', async () => {
    // Trình duyệt: ?mode=mobile hỏi chế độ như ?mode=counter, giao diện điện thoại.
    window.history.replaceState({}, '', '/?mode=mobile');
    const info = await getConnection();
    expect(info).toMatchObject({ mode: null, base_url: null, platform: 'browser' });
    expect(wantsMobileUi(info)).toBe(true);
    expect(canScanCamera()).toBe(false);
    window.history.replaceState({}, '', '/?mode=counter');
    expect(wantsMobileUi(await getConnection())).toBe(false);
    window.history.replaceState({}, '', '/');
    expect(wantsMobileUi({ mode: 'mobile', platform: 'browser' })).toBe(true);
    expect(wantsMobileUi({ mode: 'counter', platform: 'android' })).toBe(false);
    expect(wantsMobileUi({ mode: null, platform: 'desktop' })).toBe(false);
    expect(isClientMode('counter')).toBe(true);
    expect(isClientMode('mobile')).toBe(true);
    expect(isClientMode('main')).toBe(false);
    expect(isClientMode(null)).toBe(false);

    // Vỏ Android: không in, không mDNS (không gọi lệnh không tồn tại), có camera.
    tauri.isTauri.mockReturnValue(true);
    tauri.invoke.mockResolvedValue({ mode: null, base_url: null, platform: 'android' });
    const android = await getConnection();
    expect(currentPlatform()).toBe('android');
    expect(wantsMobileUi(android)).toBe(true);
    expect(canPrint()).toBe(false);
    expect(canDiscover()).toBe(false);
    expect(canScanCamera()).toBe(true);
    tauri.invoke.mockClear();
    await expect(printReceipt(receipt, config, false)).rejects.toBe('PRINT_UNAVAILABLE');
    await expect(discoverServers(3000)).resolves.toEqual([]);
    await rediscoverServer();
    expect(tauri.invoke.mock.calls).toEqual([['get_connection']]);

    // Vỏ desktop báo lại nền tảng.
    tauri.invoke.mockResolvedValue({ mode: 'main', base_url: 'http://x', platform: 'desktop' });
    await getConnection();
    expect(canPrint()).toBe(true);
    expect(canDiscover()).toBe(true);
    expect(canScanCamera()).toBe(false);
  });

  it('native: forgetServer trình duyệt dùng được với mode mobile', async () => {
    window.history.replaceState({}, '', '/?mode=mobile');
    const mobile = await setMode('mobile', 'http://192.168.1.10:47615');
    expect(mobile).toMatchObject({ mode: 'mobile', base_url: 'http://192.168.1.10:47615' });
    expect(wantsMobileUi(mobile)).toBe(true);
    await expect(deviceHostname()).resolves.toBe('Điện thoại trên trình duyệt');
    await saveDeviceCredentials('tok', 'dev-3', 'store-1');
    const forgot = await forgetServer();
    expect(forgot.mode).toBeNull();
    expect(localStorage.getItem('pos.devConnection')).toBeNull();
    expect(localStorage.getItem('pos.devCredentials')).toBeNull();
    // Vẫn mở bằng ?mode=mobile: về màn kết nối của điện thoại.
    const after = await getConnection();
    expect(after.mode).toBeNull();
    expect(wantsMobileUi(after)).toBe(true);
    expect(tauri.invoke).not.toHaveBeenCalled();
  });

  it('trong Tauri gọi đúng lệnh của vỏ', async () => {
    tauri.isTauri.mockReturnValue(true);
    tauri.invoke.mockResolvedValue({ mode: 'counter' });
    expect(canDiscover()).toBe(true);
    await getConnection();
    expect(tauri.invoke).toHaveBeenLastCalledWith('get_connection');
    await saveDeviceCredentials('tok', 'dev-2', 'store-1');
    expect(tauri.invoke).toHaveBeenLastCalledWith('save_device_credentials', {
      deviceToken: 'tok',
      deviceId: 'dev-2',
      storeId: 'store-1',
    });
    await clearDeviceCredentials();
    expect(tauri.invoke).toHaveBeenLastCalledWith('clear_device_credentials');
    await forgetServer();
    expect(tauri.invoke).toHaveBeenLastCalledWith('forget_server');
    await discoverServers(3000);
    expect(tauri.invoke).toHaveBeenLastCalledWith('discover_servers', { timeoutMs: 3000 });
    await rediscoverServer();
    expect(tauri.invoke).toHaveBeenLastCalledWith('rediscover_server');
    await deviceHostname();
    expect(tauri.invoke).toHaveBeenLastCalledWith('device_hostname');
    expect(localStorage.length).toBe(0);
  });
});

describe('in trang (hộp thoại hệ điều hành, RF7)', () => {
  beforeEach(() => {
    tauri.isTauri.mockReset();
    tauri.invoke.mockReset();
    tauri.invoke.mockResolvedValue(undefined);
    window.history.replaceState({}, '', '/');
  });

  it('printPage: desktop gọi invoke print_page; trình duyệt gọi window.print; android không gọi gì', async () => {
    const print = vi.spyOn(window, 'print').mockImplementation(() => {});

    // Trình duyệt.
    tauri.isTauri.mockReturnValue(false);
    expect(canPrintPage()).toBe(true);
    await printPage();
    expect(print).toHaveBeenCalledTimes(1);
    expect(tauri.invoke).not.toHaveBeenCalled();

    // Vỏ desktop.
    tauri.isTauri.mockReturnValue(true);
    tauri.invoke.mockResolvedValueOnce({ mode: 'main', base_url: 'http://x', platform: 'desktop' });
    await getConnection();
    tauri.invoke.mockClear();
    expect(canPrintPage()).toBe(true);
    await printPage();
    expect(tauri.invoke.mock.calls).toEqual([['print_page']]);
    expect(print).toHaveBeenCalledTimes(1);

    // Vỏ Android: không in.
    tauri.invoke.mockResolvedValueOnce({
      mode: 'mobile',
      base_url: 'http://x',
      platform: 'android',
    });
    await getConnection();
    tauri.invoke.mockClear();
    expect(canPrintPage()).toBe(false);
    await printPage();
    expect(tauri.invoke).not.toHaveBeenCalled();
    expect(print).toHaveBeenCalledTimes(1);
    print.mockRestore();
  });
});

describe('hộp thoại file và cập nhật (M7)', () => {
  beforeEach(() => {
    tauri.invoke.mockReset();
    events.listen.mockClear();
  });

  it('trình duyệt: không gọi vỏ (null / enabled false / từ chối); desktop gọi đúng lệnh', async () => {
    tauri.isTauri.mockReturnValue(false);
    expect(canPickFiles()).toBe(false);
    expect(await pickFolder('Chọn')).toBeNull();
    expect(await pickBackupFile()).toBeNull();
    expect((await checkUpdate()).enabled).toBe(false);
    await expect(installUpdate()).rejects.toBe('UPDATER_DISABLED');
    await expect(saveFile(new Uint8Array([1]), 'a.xlsx')).rejects.toBe('FILES_UNAVAILABLE');
    await onUpdateProgress(() => {});
    expect(tauri.invoke).not.toHaveBeenCalled();
    expect(events.listen).not.toHaveBeenCalled();

    tauri.isTauri.mockReturnValue(true);
    tauri.invoke.mockResolvedValueOnce({ mode: 'main', base_url: 'http://x', platform: 'desktop' });
    await getConnection();
    tauri.invoke.mockReset();
    tauri.invoke.mockResolvedValue(null);
    expect(canPickFiles()).toBe(true);
    await pickFolder('Chọn thư mục');
    await pickBackupFile();
    const bytes = new Uint8Array([1, 2, 3]);
    await saveFile(bytes, 'báo cáo.xlsx');
    await checkUpdate();
    await installUpdate();
    expect(tauri.invoke.mock.calls).toEqual([
      ['pick_folder', { title: 'Chọn thư mục' }],
      ['pick_backup_file'],
      ['save_file', bytes, { headers: { 'x-file-name': 'b%C3%A1o%20c%C3%A1o.xlsx' } }],
      ['check_update'],
      ['install_update'],
    ]);
    const cb = vi.fn();
    await onUpdateProgress(cb);
    expect(events.listen).toHaveBeenCalledWith('update-progress', expect.any(Function));
  });
});
