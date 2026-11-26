import { create } from 'zustand';

export interface ToastItem {
  id: number;
  kind: 'success' | 'error';
  message: string;
}

interface ToastState {
  items: ToastItem[];
  push: (kind: ToastItem['kind'], message: string) => void;
  dismiss: (id: number) => void;
}

let nextId = 1;

export const useToasts = create<ToastState>()((set) => ({
  items: [],
  push: (kind, message) => set((s) => ({ items: [...s.items, { id: nextId++, kind, message }] })),
  dismiss: (id) => set((s) => ({ items: s.items.filter((t) => t.id !== id) })),
}));

export const toast = {
  success: (message: string) => useToasts.getState().push('success', message),
  error: (message: string) => useToasts.getState().push('error', message),
};
