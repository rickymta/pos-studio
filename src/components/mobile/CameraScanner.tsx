import { X } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { useWriteLock } from '@/hooks/useWriteLock';
import { createDeduper } from '@/lib/scanner/dedupe';
import type { Deduper } from '@/lib/scanner/dedupe';
import { scanFeedback } from '@/lib/scanner/feedback';
import {
  cameraPermission,
  cancelScan,
  holdScanning,
  openAppSettings,
  requestCamera,
  scanOnce,
} from '@/lib/scanner/scanner';
import { vi } from '@/locales/vi';

export type ScanNext = 'continue' | 'stop';

export interface CameraScannerProps {
  /**
   * Mỗi mã mới (đã bỏ mã trùng trong 1,5 s, tính từ lúc `onCode` của mã đó xong). `'continue'`
   * thì quét tiếp (khi `continuous`).
   */
  onCode: (code: string) => Promise<ScanNext>;
  /** Quét liên tục: sau mỗi mã quay lại quét, tới khi người dùng Huỷ hoặc `onCode` trả `'stop'`. */
  continuous?: boolean;
  onClose: () => void;
  /** Dòng hướng dẫn trên khung ngắm. */
  hint?: string;
  /** Thẻ của mã vừa quét (quét liên tục), hiện ở cuối lớp phủ. */
  children?: ReactNode;
  /**
   * Bộ chống trùng dùng chung giữa các lần mở camera (vd. kiểm kho mở lại camera sau hộp chọn
   * lô). Không truyền thì mỗi lần mở có một bộ riêng. Truyền một hàm ổn định (không đổi mỗi lần
   * render).
   */
  dedupe?: Deduper;
}

type Phase = 'starting' | 'scanning' | 'denied' | 'failed';

const t = vi.scanner;
const bigBtn = 'min-h-11 rounded-lg px-4 py-2 font-medium';

/**
 * Lớp phủ quét camera toàn màn hình (`data-scan-overlay`, A5). Camera của plugin vẽ sau webview
 * trong suốt; lớp này vẽ khung ngắm, nút Huỷ và thẻ kết quả. Mọi đường thoát (quét xong, Huỷ, nút
 * Back của Android, lỗi, mất quyền, mất kết nối) đều tắt camera và trả lại nền (RF5).
 */
export function CameraScanner({
  onCode,
  continuous = false,
  onClose,
  hint,
  children,
  dedupe: sharedDedupe,
}: CameraScannerProps) {
  const [phase, setPhase] = useState<Phase>('starting');
  const [attempt, setAttempt] = useState(0);
  const locked = useWriteLock();
  const onCodeRef = useRef(onCode);
  const onCloseRef = useRef(onClose);
  useEffect(() => {
    onCodeRef.current = onCode;
    onCloseRef.current = onClose;
  });
  const [ownDedupe] = useState(() => createDeduper());
  const dedupe = sharedDedupe ?? ownDedupe;
  const closedRef = useRef(false);
  /** Mục `history` đẩy lúc mở để nút Back của Android đóng lớp phủ thay vì rời trang. */
  const historyMark = useId();

  const closeRef = useRef<(viaBack: boolean) => void>(() => {});
  useEffect(() => {
    closeRef.current = (viaBack: boolean) => {
      if (closedRef.current) return;
      closedRef.current = true;
      cancelScan();
      const state = window.history.state as { posScan?: string } | null;
      if (!viaBack && state?.posScan === historyMark) window.history.back();
      onCloseRef.current();
    };
  }, [historyMark]);

  // Nút Back: đẩy một mục khi mở (một lần, kể cả khi effect chạy lại), `popstate` → đóng.
  useEffect(() => {
    const base = (window.history.state as Record<string, unknown> | null) ?? {};
    if (base.posScan !== historyMark) {
      window.history.pushState({ ...base, posScan: historyMark }, '');
    }
    const onPop = () => closeRef.current(true);
    window.addEventListener('popstate', onPop);
    return () => {
      window.removeEventListener('popstate', onPop);
      cancelScan();
    };
  }, [historyMark]);

  // Quyền camera.
  useEffect(() => {
    let live = true;
    void (async () => {
      try {
        let perm = await cameraPermission();
        if (perm === 'prompt') perm = await requestCamera();
        if (live) setPhase(perm === 'granted' ? 'scanning' : 'denied');
      } catch {
        if (live) setPhase('failed');
      }
    })();
    return () => {
      live = false;
    };
  }, [attempt]);

  // Vòng quét: dừng khi mất kết nối (khoá ghi), chạy lại khi nối lại.
  useEffect(() => {
    if (phase !== 'scanning' || locked) return;
    let stopped = false;
    const release = holdScanning();
    void (async () => {
      while (!stopped) {
        let code: string | null;
        try {
          code = await scanOnce();
        } catch {
          if (!stopped) setPhase('failed');
          return;
        }
        if (stopped) return;
        if (code === null) {
          closeRef.current(false);
          return;
        }
        if (!dedupe(code)) continue;
        scanFeedback('ok');
        let next: ScanNext;
        try {
          next = await onCodeRef.current(code);
        } catch {
          next = 'continue';
        }
        if (stopped) return;
        // Cửa sổ chống trùng bắt đầu khi xử lý xong (POST có thể mất ≥ 1 s khi gửi lại), không
        // phải lúc đọc được mã: món hàng còn trước camera thì không bị đếm lần nữa (RF5).
        dedupe.arm(code);
        if (next === 'stop' || !continuous) {
          closeRef.current(false);
          return;
        }
      }
    })();
    return () => {
      stopped = true;
      cancelScan();
      release();
    };
  }, [phase, locked, continuous, dedupe]);

  const live = phase === 'scanning' && !locked;
  let message: ReactNode = null;
  if (phase === 'starting') message = <p>{t.starting}</p>;
  else if (phase === 'denied') {
    message = (
      <div className="space-y-3">
        <p>{t.denied}</p>
        <button
          type="button"
          className={`${bigBtn} bg-white text-slate-900`}
          onClick={() => void openAppSettings().catch(() => {})}
        >
          {t.openSettings}
        </button>
        <button
          type="button"
          className={`${bigBtn} ml-2 border border-white/60`}
          onClick={() => {
            setPhase('starting');
            setAttempt((a) => a + 1);
          }}
        >
          {t.tryAgain}
        </button>
      </div>
    );
  } else if (phase === 'failed') {
    message = (
      <div className="space-y-3">
        <p>{t.failed}</p>
        <button
          type="button"
          className={`${bigBtn} border border-white/60`}
          onClick={() => {
            setPhase('starting');
            setAttempt((a) => a + 1);
          }}
        >
          {t.tryAgain}
        </button>
      </div>
    );
  } else if (locked) message = <p role="alert">{vi.connection.writeLocked}</p>;

  return createPortal(
    <div
      data-scan-overlay
      role="dialog"
      aria-label={t.camera}
      className={`fixed inset-0 z-[60] flex flex-col text-white ${live ? 'bg-transparent' : 'bg-slate-900'}`}
    >
      <div className="flex items-center justify-between bg-black/50 px-3 pt-[max(0.5rem,env(safe-area-inset-top))] pb-2">
        <span className="font-medium">{hint ?? t.aim}</span>
        <button
          type="button"
          className={`${bigBtn} flex items-center gap-1 bg-white/90 text-slate-900`}
          onClick={() => closeRef.current(false)}
        >
          <X size={18} />
          {t.cancel}
        </button>
      </div>
      <div className="flex flex-1 items-center justify-center p-6 text-center">
        {live ? (
          <div
            aria-hidden
            className="aspect-[4/3] w-full max-w-xs rounded-xl border-4 border-white/90 shadow-[0_0_0_100vmax_rgba(0,0,0,0.35)]"
          />
        ) : (
          message
        )}
      </div>
      {children && (
        <div className="bg-white px-3 pt-3 pb-[max(0.75rem,env(safe-area-inset-bottom))] text-slate-900">
          {children}
        </div>
      )}
    </div>,
    document.body,
  );
}
