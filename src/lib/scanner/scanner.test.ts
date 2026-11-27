import { fakeScanner as fake } from '@/test/fakeScanner';

vi.mock(
  '@tauri-apps/plugin-barcode-scanner',
  async () => (await import('@/test/fakeScanner')).fakeScanner,
);

import {
  cameraPermission,
  cancelScan,
  holdScanning,
  openAppSettings,
  requestCamera,
  SCAN_FORMATS,
  scanOnce,
} from './scanner';

const scanning = () => document.documentElement.classList.contains('scanning');

async function started() {
  await vi.waitFor(() => expect(fake.scanning).toBe(true));
}

beforeEach(() => {
  fake.reset();
});

describe('scanOnce', () => {
  it('scanOnce: thêm rồi gỡ html.scanning dù plugin trả mã, huỷ ("cancelled" → null) hay lỗi; lỗi gọi cancel()', async () => {
    // Trả mã.
    let p = scanOnce();
    await started();
    expect(scanning()).toBe(true);
    expect(fake.scan).toHaveBeenLastCalledWith({ windowed: true, formats: [...SCAN_FORMATS] });
    fake.emit('8934588012345');
    await expect(p).resolves.toBe('8934588012345');
    expect(scanning()).toBe(false);
    expect(fake.cancel).not.toHaveBeenCalled();

    // Plugin báo huỷ.
    p = scanOnce();
    await started();
    fake.fail('cancelled');
    await expect(p).resolves.toBeNull();
    expect(scanning()).toBe(false);
    expect(fake.cancel).not.toHaveBeenCalled();

    // Lỗi khác: ném lại, tắt camera.
    p = scanOnce();
    await started();
    fake.fail(new Error('camera hỏng'));
    await expect(p).rejects.toThrow('camera hỏng');
    expect(scanning()).toBe(false);
    expect(fake.cancel).toHaveBeenCalledTimes(1);

    // Huỷ từ giao diện (nút Huỷ / Back): null, plugin.cancel().
    p = scanOnce();
    await started();
    cancelScan();
    await expect(p).resolves.toBeNull();
    expect(scanning()).toBe(false);
    expect(fake.cancel).toHaveBeenCalledTimes(2);
  });

  it('huỷ trước khi plugin bắt đầu quét thì không mở camera', async () => {
    const p = scanOnce();
    cancelScan();
    await expect(p).resolves.toBeNull();
    expect(fake.scan).not.toHaveBeenCalled();
    expect(scanning()).toBe(false);
  });

  it('holdScanning đếm số nơi giữ lớp: chỉ gỡ khi nơi cuối cùng thả', async () => {
    const release = holdScanning();
    const p = scanOnce();
    await started();
    fake.emit('123');
    await p;
    expect(scanning()).toBe(true);
    release();
    release();
    expect(scanning()).toBe(false);
  });

  it('quyền camera: prompt-with-rationale coi như prompt; mở cài đặt gọi plugin', async () => {
    fake.checkPermissions.mockResolvedValue('prompt-with-rationale');
    await expect(cameraPermission()).resolves.toBe('prompt');
    fake.requestPermissions.mockResolvedValue('denied');
    await expect(requestCamera()).resolves.toBe('denied');
    await openAppSettings();
    expect(fake.openAppSettings).toHaveBeenCalledOnce();
  });
});
