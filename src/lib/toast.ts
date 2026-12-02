import { create } from 'zustand';

/** Nút kèm thông báo (vd. "In A4" khi chưa chọn máy in nhiệt). */
export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface ToastItem {
  id: number;
  kind: 'success' | 'error';
  message: string;
  action?: ToastAction;
}

interface ToastState {
  items: ToastItem[];
  push: (kind: ToastItem['kind'], message: string, action?: ToastAction) => void;
  dismiss: (id: number) => void;
}

let nextId = 1;

export const useToasts = create<ToastState>()((set) => ({
  items: [],
  push: (kind, message, action) =>
    set((s) => ({ items: [...s.items, { id: nextId++, kind, message, action }] })),
  dismiss: (id) => set((s) => ({ items: s.items.filter((t) => t.id !== id) })),
}));

export const toast = {
  success: (message: string, action?: ToastAction) =>
    useToasts.getState().push('success', message, action),
  error: (message: string, action?: ToastAction) =>
    useToasts.getState().push('error', message, action),
};
