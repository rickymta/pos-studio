import { create } from 'zustand';

/** Trạng thái kênh sự kiện WS tới máy chính (không lưu lại khi mở lại ứng dụng). */
export type ConnectionStatus = 'connecting' | 'online' | 'offline';
/** `shutdown`: máy chính tắt êm; `lost`: đang nối thì rớt / im lặng quá lâu; `network`: không nối được. */
export type OfflineReason = 'shutdown' | 'lost' | 'network';

export interface StatusInfo {
  reason?: OfflineReason;
  /** Số lần nối hỏng liên tiếp (0 khi đang online). */
  attempt: number;
  /** Lúc (ms) sẽ thử nối lại. */
  nextRetryAt?: number;
}

interface ConnectionState {
  status: ConnectionStatus;
  reason?: OfflineReason;
  attempt: number;
  nextRetryAt?: number;
  lastOnlineAt?: number;
  setStatus: (status: ConnectionStatus, info?: StatusInfo) => void;
  /** Thử nối lại ngay (nút "Thử ngay"); không có kênh sự kiện thì không làm gì. */
  retryNow: () => void;
  /** `EventsBridge` đăng ký hàm thử lại của kênh đang chạy. */
  setRetry: (fn: (() => void) | undefined) => void;
  /** Về trạng thái ban đầu (`connecting`) khi kênh sự kiện dừng (đăng xuất, đổi máy chính). */
  reset: () => void;
}

let retryFn: (() => void) | undefined;

export const useConnection = create<ConnectionState>()((set) => ({
  status: 'connecting',
  attempt: 0,
  setStatus: (status, info) =>
    set((s) => ({
      status,
      reason: status === 'offline' ? info?.reason : undefined,
      attempt: info?.attempt ?? 0,
      nextRetryAt: status === 'offline' ? info?.nextRetryAt : undefined,
      lastOnlineAt: status === 'online' ? Date.now() : s.lastOnlineAt,
    })),
  retryNow: () => retryFn?.(),
  setRetry: (fn) => {
    retryFn = fn;
  },
  reset: () => {
    retryFn = undefined;
    set({
      status: 'connecting',
      reason: undefined,
      attempt: 0,
      nextRetryAt: undefined,
    });
  },
}));

/** Khoá ghi khi mất kết nối với máy chính (lúc mới mở, `connecting`, không khoá). */
export function isWriteLocked(): boolean {
  return useConnection.getState().status === 'offline';
}
