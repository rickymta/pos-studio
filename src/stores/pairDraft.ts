import { create } from 'zustand';

/** Mã ghép nối hết hạn sau 5 phút trên máy chính; bản nháp cũ hơn thì bỏ. */
export const PAIR_DRAFT_TTL_MS = 5 * 60_000;

export interface PairDraft {
  code: string;
  storeId: string;
}

interface PairDraftState {
  code: string | null;
  storeId: string | null;
  /** Lúc (ms) đọc được mã từ QR. */
  at: number;
  set: (code: string, storeId: string, now?: number) => void;
  /** Mã còn hạn (không xoá). */
  peek: (now?: number) => PairDraft | null;
  /** Trả mã còn hạn rồi xoá. */
  take: (now?: number) => PairDraft | null;
  clear: () => void;
}

/**
 * Mã ghép nối đọc từ QR ở màn kết nối của điện thoại, chuyển sang màn ghép nối (sau khi đã lưu
 * địa chỉ máy chính). Chỉ trong bộ nhớ, **không** lưu lại (mã ghép nối không ra khỏi bộ nhớ).
 */
export const usePairDraft = create<PairDraftState>()((set, get) => ({
  code: null,
  storeId: null,
  at: 0,
  set: (code, storeId, now = Date.now()) => set({ code, storeId, at: now }),
  peek: (now = Date.now()) => {
    const { code, storeId, at } = get();
    if (!code || !storeId || now - at > PAIR_DRAFT_TTL_MS) return null;
    return { code, storeId };
  },
  take: (now = Date.now()) => {
    const d = get().peek(now);
    get().clear();
    return d;
  },
  clear: () => set({ code: null, storeId: null, at: 0 }),
}));
