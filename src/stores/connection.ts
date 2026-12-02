import { create } from 'zustand';

/** Trạng thái kênh sự kiện WS tới máy chính (không lưu lại khi mở lại ứng dụng). */
export type ConnectionStatus = 'connecting' | 'online' | 'offline';
/**
 * `shutdown`: máy chính tắt êm; `lost`: đang nối thì rớt / im lặng quá lâu; `network`: không nối
 * được; `maintenance`: máy chính đang khôi phục dữ liệu (đóng 1012, M7).
 */
export type OfflineReason = 'shutdown' | 'lost' | 'network' | 'maintenance';

/** Sau một phản hồi 503 `SERVER_MAINTENANCE`, khoá ghi trong chừng này (gia hạn mỗi lần gặp lại). */
export const MAINTENANCE_HOLD_MS = 15_000;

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
  /**
   * Máy chính vừa trả 503 `SERVER_MAINTENANCE` (đang khôi phục): khoá ghi như mất kết nối, tự hết
   * sau [`MAINTENANCE_HOLD_MS`] hoặc khi kênh sự kiện nối lại.
   */
  maintenance: boolean;
  setStatus: (status: ConnectionStatus, info?: StatusInfo) => void;
  /** Ghi nhận 503 `SERVER_MAINTENANCE` (client HTTP gọi). */
  noteMaintenance: () => void;
  /** Thử nối lại ngay (nút "Thử ngay"); không có kênh sự kiện thì không làm gì. */
  retryNow: () => void;
  /** `EventsBridge` đăng ký hàm thử lại của kênh đang chạy. */
  setRetry: (fn: (() => void) | undefined) => void;
  /** Về trạng thái ban đầu (`connecting`) khi kênh sự kiện dừng (đăng xuất, đổi máy chính). */
  reset: () => void;
}

let retryFn: (() => void) | undefined;
let maintenanceTimer: ReturnType<typeof setTimeout> | undefined;

export const useConnection = create<ConnectionState>()((set) => ({
  status: 'connecting',
  attempt: 0,
  maintenance: false,
  setStatus: (status, info) =>
    set((s) => ({
      status,
      reason: status === 'offline' ? info?.reason : undefined,
      attempt: info?.attempt ?? 0,
      nextRetryAt: status === 'offline' ? info?.nextRetryAt : undefined,
      lastOnlineAt: status === 'online' ? Date.now() : s.lastOnlineAt,
      maintenance: status === 'online' ? false : s.maintenance,
    })),
  noteMaintenance: () => {
    clearTimeout(maintenanceTimer);
    maintenanceTimer = setTimeout(() => set({ maintenance: false }), MAINTENANCE_HOLD_MS);
    set({ maintenance: true });
    // Kênh sự kiện đang chờ backoff thì thử ngay: máy chính có thể đã xong.
    retryFn?.();
  },
  retryNow: () => retryFn?.(),
  setRetry: (fn) => {
    retryFn = fn;
  },
  reset: () => {
    retryFn = undefined;
    clearTimeout(maintenanceTimer);
    set({
      status: 'connecting',
      reason: undefined,
      attempt: 0,
      nextRetryAt: undefined,
      maintenance: false,
    });
  },
}));

/**
 * Khoá ghi khi mất kết nối với máy chính hoặc máy chính đang khôi phục dữ liệu (lúc mới mở,
 * `connecting`, không khoá).
 */
export function isWriteLocked(): boolean {
  const s = useConnection.getState();
  return s.status === 'offline' || s.maintenance;
}
