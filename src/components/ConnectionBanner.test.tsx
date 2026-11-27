import { act, fireEvent, render, screen } from '@testing-library/react';
import { vi as t } from '@/locales/vi';
import { useConnection } from '@/stores/connection';
import { ConnectionBanner, RECONNECTED_MS, WriteLockNote } from './ConnectionBanner';

beforeEach(() => {
  vi.useFakeTimers();
  useConnection.getState().reset();
});
afterEach(() => {
  vi.useRealTimers();
});

describe('ConnectionBanner', () => {
  it('offline/lost hiện "Mất kết nối máy chính" và nút Thử ngay gọi retryNow; shutdown hiện "Máy chính đã tắt"; online ẩn', () => {
    const retry = vi.fn();
    useConnection.getState().setRetry(retry);
    const view = render(
      <>
        <ConnectionBanner />
        <WriteLockNote />
      </>,
    );
    expect(view.container.textContent).toBe('');

    act(() =>
      useConnection
        .getState()
        .setStatus('offline', { reason: 'lost', attempt: 1, nextRetryAt: Date.now() + 4000 }),
    );
    expect(screen.getByRole('status').textContent).toContain('Mất kết nối máy chính');
    expect(screen.getByText(t.connection.writeLocked)).toBeTruthy();
    act(() => vi.advanceTimersByTime(1000));
    expect(screen.getByText(t.connection.lost(3))).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.connection.retryNow }));
    expect(retry).toHaveBeenCalledTimes(1);

    act(() => useConnection.getState().setStatus('offline', { reason: 'shutdown', attempt: 1 }));
    expect(screen.getByRole('status').textContent).toBe(t.connection.shutdown);
    expect(screen.queryByRole('button', { name: t.connection.retryNow })).toBeNull();

    act(() => useConnection.getState().setStatus('online'));
    expect(screen.getByRole('status').textContent).toBe(t.connection.reconnected);
    expect(screen.queryByText(t.connection.writeLocked)).toBeNull();
    act(() => vi.advanceTimersByTime(RECONNECTED_MS));
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('lúc mới mở (connecting → online) không hiện "Đã kết nối lại"', () => {
    render(<ConnectionBanner />);
    act(() => useConnection.getState().setStatus('online'));
    expect(screen.queryByRole('status')).toBeNull();
  });
});
