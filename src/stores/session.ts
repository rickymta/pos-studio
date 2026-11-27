import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import type { components } from '@/lib/api/schema';

export type LoginOutput = components['schemas']['LoginResponse'];
export type UserDto = components['schemas']['UserDto'];

interface SessionState {
  deviceToken?: string;
  sessionToken?: string;
  user?: UserDto;
  permissions: string[];
  discountMaxPct?: number;
  setDevice: (token: string) => void;
  setLogin: (out: LoginOutput) => void;
  setMe: (me: components['schemas']['MeResponse']) => void;
  /** Xoá phiên đăng nhập, giữ token thiết bị. */
  clearSession: () => void;
  can: (p: string) => boolean;
}

export const useSession = create<SessionState>()(
  persist(
    (set, get) => ({
      permissions: [],
      setDevice: (token) => set({ deviceToken: token }),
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
        sessionToken: s.sessionToken,
        user: s.user,
        permissions: s.permissions,
        discountMaxPct: s.discountMaxPct,
      }),
    },
  ),
);
