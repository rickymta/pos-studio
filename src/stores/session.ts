import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import type { components } from '@/lib/api/schema';

export type LoginOutput = components['schemas']['LoginResponse'];
export type UserDto = components['schemas']['UserDto'];

interface SessionState {
  deviceToken?: string;
  /** Tên thiết bị này (lúc ghép nối, rồi theo `/auth/me`); màn đăng nhập quầy phụ hiện ra. */
  deviceName?: string;
  sessionToken?: string;
  user?: UserDto;
  permissions: string[];
  discountMaxPct?: number;
  /** Thiết bị này vừa bị thu hồi (màn ghép nối hiện thêm dòng giải thích). */
  deviceRevoked: boolean;
  /** Máy chính không còn nhận ra token của thiết bị này (`DEVICE_UNKNOWN` / WS 4404). */
  deviceUnknown: boolean;
  /** Tên thiết bị trước khi mất token (thu hồi / không còn nhận ra): tên mặc định khi ghép lại. */
  lastDeviceName?: string;
  /**
   * Kỷ nguyên máy chính cao nhất đã thấy theo cửa hàng (`store_id` → `main_epoch`, V12): máy trả
   * lời kỷ nguyên thấp hơn là máy chính cũ, không nối. Giữ qua đổi máy chính / ghép nối lại.
   */
  knownEpoch: Record<string, number>;
  /** Ghi nhận kỷ nguyên `epoch` của cửa hàng (chỉ tăng). */
  noteEpoch: (storeId: string, epoch: number) => void;
  /** Đặt token thiết bị; `name` không truyền thì giữ tên cũ khi token không đổi. */
  setDevice: (token: string, name?: string) => void;
  /** Bị thu hồi: xoá token thiết bị và phiên, bật `deviceRevoked`, nhớ tên thiết bị. */
  markDeviceRevoked: () => void;
  /** Máy chính không nhận ra token: như `markDeviceRevoked` nhưng bật `deviceUnknown`. */
  markDeviceUnknown: () => void;
  /** Người dùng chọn ghép nối lại: bỏ token thiết bị và phiên, nhớ tên, không bật cờ nào. */
  releaseDevice: () => void;
  /** Bỏ token thiết bị và phiên (quên máy chính). */
  clearDevice: () => void;
  setLogin: (out: LoginOutput) => void;
  setMe: (me: components['schemas']['MeResponse']) => void;
  /** Xoá phiên đăng nhập, giữ token thiết bị. */
  clearSession: () => void;
  can: (p: string) => boolean;
}

/** Bỏ token thiết bị và phiên, giữ tên thiết bị cũ để ghép lại (`lastDeviceName`). */
function lostDevice(
  s: SessionState,
  reason: 'revoked' | 'unknown' | 'released',
): Partial<SessionState> {
  return {
    deviceToken: undefined,
    deviceName: undefined,
    lastDeviceName: s.deviceName ?? s.lastDeviceName,
    deviceRevoked: reason === 'revoked',
    deviceUnknown: reason === 'unknown',
    sessionToken: undefined,
    user: undefined,
    permissions: [],
    discountMaxPct: undefined,
  };
}

export const useSession = create<SessionState>()(
  persist(
    (set, get) => ({
      permissions: [],
      deviceRevoked: false,
      deviceUnknown: false,
      knownEpoch: {},
      noteEpoch: (storeId, epoch) => {
        if (!storeId || !Number.isFinite(epoch)) return;
        const known = get().knownEpoch[storeId];
        if (known !== undefined && known >= epoch) return;
        set((s) => ({ knownEpoch: { ...s.knownEpoch, [storeId]: epoch } }));
      },
      setDevice: (token, name) =>
        set((s) => ({
          deviceToken: token,
          deviceName: name ?? (s.deviceToken === token ? s.deviceName : undefined),
          deviceRevoked: false,
          deviceUnknown: false,
        })),
      markDeviceRevoked: () => set((s) => lostDevice(s, 'revoked')),
      markDeviceUnknown: () => set((s) => lostDevice(s, 'unknown')),
      releaseDevice: () => set((s) => lostDevice(s, 'released')),
      clearDevice: () =>
        set({
          deviceToken: undefined,
          deviceName: undefined,
          lastDeviceName: undefined,
          deviceRevoked: false,
          deviceUnknown: false,
          sessionToken: undefined,
          user: undefined,
          permissions: [],
          discountMaxPct: undefined,
        }),
      setLogin: (out) =>
        set({
          sessionToken: out.session_token,
          user: out.user,
          permissions: out.permissions,
          // Mức giảm giá của người trước không được dùng cho người mới; `/auth/me` nạp lại.
          discountMaxPct: undefined,
        }),
      setMe: (me) =>
        set({
          user: me.user,
          permissions: me.permissions,
          // Phòng khi phản hồi thiếu `device`: giữ tên đã biết.
          deviceName: me.device?.name ?? get().deviceName,
          discountMaxPct: me.discount_max_pct ?? undefined,
        }),
      clearSession: () =>
        set({
          sessionToken: undefined,
          user: undefined,
          permissions: [],
          discountMaxPct: undefined,
        }),
      can: (p) => get().permissions.includes(p),
    }),
    {
      name: 'pos.session',
      partialize: (s) => ({
        deviceToken: s.deviceToken,
        deviceName: s.deviceName,
        deviceRevoked: s.deviceRevoked,
        deviceUnknown: s.deviceUnknown,
        lastDeviceName: s.lastDeviceName,
        sessionToken: s.sessionToken,
        user: s.user,
        permissions: s.permissions,
        discountMaxPct: s.discountMaxPct,
        knownEpoch: s.knownEpoch,
      }),
    },
  ),
);
