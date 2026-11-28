import { act, fireEvent, render, screen } from '@testing-library/react';
import { fakeScanner as fake } from '@/test/fakeScanner';
import { vi as t } from '@/locales/vi';
import { useConnection } from '@/stores/connection';
import { createDeduper } from '@/lib/scanner/dedupe';
import { CameraScanner } from './CameraScanner';
import type { ScanNext } from './CameraScanner';

vi.mock(
  '@tauri-apps/plugin-barcode-scanner',
  async () => (await import('@/test/fakeScanner')).fakeScanner,
);
vi.mock('@/lib/scanner/feedback', () => ({ scanFeedback: vi.fn() }));

const scanningClass = () => document.documentElement.classList.contains('scanning');

async function waitScanning() {
  await vi.waitFor(() => expect(fake.scanning).toBe(true));
}

beforeEach(() => {
  fake.reset();
  useConnection.getState().reset();
  window.history.replaceState({}, '', '/');
});

describe('CameraScanner', () => {
  it('CameraScanner: continuous gọi onCode cho từng mã, bỏ mã trùng; Huỷ và popstate đóng và gọi cancel', async () => {
    const onCode = vi.fn(() => Promise.resolve('continue' as const));
    const onClose = vi.fn();
    const view = render(<CameraScanner continuous onCode={onCode} onClose={onClose} />);
    expect(document.querySelector('[data-scan-overlay]')).not.toBeNull();
    await waitScanning();
    expect(scanningClass()).toBe(true);

    await act(async () => fake.emit('8934588012345'));
    await waitScanning();
    await act(async () => fake.emit('8934588012345')); // trùng trong 1,5 s: bỏ
    await waitScanning();
    await act(async () => fake.emit('8935049500018'));
    await waitScanning();
    expect(onCode.mock.calls).toEqual([['8934588012345'], ['8935049500018']]);

    // Huỷ: đóng, tắt camera, trả lại nền, bỏ mục history đã đẩy.
    const cancels = fake.cancel.mock.calls.length;
    fireEvent.click(screen.getByRole('button', { name: t.scanner.cancel }));
    expect(onClose).toHaveBeenCalledOnce();
    await vi.waitFor(() => expect(fake.cancel.mock.calls.length).toBeGreaterThan(cancels));
    view.unmount();
    expect(scanningClass()).toBe(false);

    // Nút Back của Android (popstate) cũng đóng.
    fake.reset();
    const onClose2 = vi.fn();
    const view2 = render(<CameraScanner continuous onCode={onCode} onClose={onClose2} />);
    await waitScanning();
    expect((window.history.state as { posScan?: string }).posScan).toBeTruthy();
    act(() => {
      window.dispatchEvent(new PopStateEvent('popstate', { state: {} }));
    });
    expect(onClose2).toHaveBeenCalledOnce();
    await vi.waitFor(() => expect(fake.cancel).toHaveBeenCalled());
    view2.unmount();
    expect(scanningClass()).toBe(false);
  });

  it('cửa sổ chống trùng tính từ lúc onCode xong: POST chậm hơn 1,5 s không làm đếm lại mã còn trước camera', async () => {
    let now = 50_000;
    const dedupe = createDeduper(1500, () => now);
    let finish: (v: ScanNext) => void = () => {};
    const onCode = vi.fn(
      () =>
        new Promise<ScanNext>((r) => {
          finish = r;
        }),
    );
    render(<CameraScanner continuous dedupe={dedupe} onCode={onCode} onClose={vi.fn()} />);
    await waitScanning();
    await act(async () => fake.emit('8934588012345'));
    expect(onCode).toHaveBeenCalledOnce();
    // POST (kèm gửi lại) mất 2,5 s.
    now += 2500;
    await act(async () => finish('continue'));
    await waitScanning();
    now += 1000;
    await act(async () => fake.emit('8934588012345')); // vẫn trong 1,5 s kể từ lúc xong: bỏ
    await waitScanning();
    expect(onCode).toHaveBeenCalledOnce();
    now += 600;
    await act(async () => fake.emit('8934588012345')); // quá cửa sổ: tính
    await vi.waitFor(() => expect(onCode).toHaveBeenCalledTimes(2));
  });

  it('không liên tục: đóng sau mã đầu tiên; onCode trả stop cũng đóng', async () => {
    const onCode = vi.fn(() => Promise.resolve('continue' as const));
    const onClose = vi.fn();
    render(<CameraScanner onCode={onCode} onClose={onClose} />);
    await waitScanning();
    await act(async () => fake.emit('123456'));
    await vi.waitFor(() => expect(onClose).toHaveBeenCalledOnce());
    expect(onCode).toHaveBeenCalledWith('123456');
    expect(fake.scan).toHaveBeenCalledTimes(1);
  });

  it('CameraScanner: quyền denied hiện nút mở cài đặt; write lock dừng quét', async () => {
    fake.checkPermissions.mockResolvedValue('denied');
    const view = render(<CameraScanner onCode={vi.fn()} onClose={vi.fn()} />);
    fireEvent.click(await screen.findByRole('button', { name: t.scanner.openSettings }));
    await vi.waitFor(() => expect(fake.openAppSettings).toHaveBeenCalledOnce());
    expect(fake.scan).not.toHaveBeenCalled();
    expect(scanningClass()).toBe(false);
    view.unmount();

    // Chưa hỏi quyền: xin quyền rồi quét.
    fake.reset();
    fake.checkPermissions.mockResolvedValue('prompt');
    const view2 = render(<CameraScanner onCode={vi.fn()} onClose={vi.fn()} />);
    await waitScanning();
    expect(fake.requestPermissions).toHaveBeenCalledOnce();

    // Mất kết nối: dừng quét, hiện lý do; nối lại thì quét tiếp.
    act(() => useConnection.getState().setStatus('offline', { reason: 'lost', attempt: 1 }));
    expect((await screen.findByRole('alert')).textContent).toBe(t.connection.writeLocked);
    await vi.waitFor(() => expect(fake.scanning).toBe(false));
    expect(fake.cancel).toHaveBeenCalled();
    expect(scanningClass()).toBe(false);
    act(() => useConnection.getState().setStatus('online', { attempt: 0 }));
    await waitScanning();
    expect(fake.scan).toHaveBeenCalledTimes(2);
    view2.unmount();
  });
});
