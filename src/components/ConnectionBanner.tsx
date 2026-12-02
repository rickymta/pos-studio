import { CircleCheck, DatabaseBackup, PowerOff, WifiOff } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useIsNarrow } from '@/hooks/useMediaQuery';
import { useWriteLock } from '@/hooks/useWriteLock';
import { vi } from '@/locales/vi';
import { useConnection } from '@/stores/connection';

/** Thời gian hiện "Đã kết nối lại" sau khi nối lại được. */
export const RECONNECTED_MS = 3000;

/**
 * Trạng thái kênh sự kiện tới máy chính: đỏ khi mất kết nối (kèm "Thử ngay"), xám khi máy chính
 * tắt êm, xanh 3 giây khi vừa nối lại; còn lại ẩn. Lúc đang mất kết nối mọi thao tác ghi bị khoá
 * (N10).
 */
export function ConnectionBanner() {
  const status = useConnection((s) => s.status);
  const reason = useConnection((s) => s.reason);
  const nextRetryAt = useConnection((s) => s.nextRetryAt);
  const maintenance = useConnection((s) => s.maintenance);
  const [countdown, setCountdown] = useState<{ at: number; secs: number } | null>(null);
  const [recovered, setRecovered] = useState(false);
  // Điện thoại: câu ngắn, để banner không chiếm ba dòng.
  const narrow = useIsNarrow();

  useEffect(() => {
    if (status !== 'offline' || nextRetryAt === undefined) return;
    const tick = () =>
      setCountdown({
        at: nextRetryAt,
        secs: Math.max(0, Math.ceil((nextRetryAt - Date.now()) / 1000)),
      });
    const timer = setInterval(tick, 250);
    return () => clearInterval(timer);
  }, [status, nextRetryAt]);

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const unsub = useConnection.subscribe((s, prev) => {
      if (s.status === 'online' && prev.status === 'offline') {
        setRecovered(true);
        clearTimeout(timer);
        timer = setTimeout(() => setRecovered(false), RECONNECTED_MS);
      } else if (s.status === 'offline') {
        clearTimeout(timer);
        setRecovered(false);
      }
    });
    return () => {
      unsub();
      clearTimeout(timer);
    };
  }, []);

  if (maintenance || (status === 'offline' && reason === 'maintenance')) {
    return (
      <div
        role="status"
        className="flex shrink-0 items-center gap-2 border-b border-amber-600 bg-amber-500 px-3 py-2 text-white sm:px-4"
      >
        <DatabaseBackup size={16} className="shrink-0" />
        <span className="flex-1">{vi.connection.maintenance}</span>
      </div>
    );
  }
  if (status === 'offline') {
    if (reason === 'shutdown') {
      return (
        <div
          role="status"
          className="flex shrink-0 items-center gap-2 border-b border-slate-300 bg-slate-700 px-3 py-2 text-white sm:px-4"
        >
          <PowerOff size={16} className="shrink-0" />
          <span className="flex-1">{vi.connection.shutdown}</span>
        </div>
      );
    }
    const secs = countdown && countdown.at === nextRetryAt ? countdown.secs : null;
    return (
      <div
        role="status"
        className="flex shrink-0 items-center gap-2 border-b border-red-700 bg-red-600 px-3 py-2 text-white sm:px-4"
      >
        <WifiOff size={16} className="shrink-0" />
        <span className="min-w-0 flex-1">
          {narrow ? vi.connection.lostShort(secs) : vi.connection.lost(secs)}
        </span>
        <button
          type="button"
          className="min-h-9 shrink-0 rounded border border-white/60 px-3 py-1 hover:bg-red-700"
          onClick={() => useConnection.getState().retryNow()}
        >
          {vi.connection.retryNow}
        </button>
      </div>
    );
  }
  if (status === 'online' && recovered) {
    return (
      <div
        role="status"
        className="flex shrink-0 items-center gap-2 border-b border-green-700 bg-green-600 px-3 py-2 text-white sm:px-4"
      >
        <CircleCheck size={16} />
        <span>{vi.connection.reconnected}</span>
      </div>
    );
  }
  return null;
}

/** Dòng nhắc trong hộp thoại ghi (banner bị lớp phủ che): chỉ hiện khi đang khoá ghi. */
export function WriteLockNote() {
  const locked = useWriteLock();
  if (!locked) return null;
  return (
    <p role="alert" className="text-red-600">
      {vi.connection.writeLocked}
    </p>
  );
}
