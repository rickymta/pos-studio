import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import type { components } from '@/lib/api/schema';
import { formatVnd } from '@/lib/format';
import { uuid7 } from '@/lib/uuid7';
import { vi } from '@/locales/vi';
import type { CartLine, CheckoutRequest, Discount, PosTab, TabCustomer } from './posModel';

type SaleLookup = components['schemas']['SaleLookupDto'];

/** Khoá localStorage: hoá đơn chờ lưu theo thiết bị, còn sau khi tắt mở lại ứng dụng. */
export const POS_STORAGE_KEY = 'pos.tabs.v1';
export const MAX_TABS = 20;

/** Phần sửa được của một dòng. */
export type LinePatch = Partial<Pick<CartLine, 'qty_milli' | 'unit_price' | 'discount'>>;

interface PosState {
  tabs: PosTab[];
  activeId: string;
  /** Mở tab mới và chuyển sang; `false` khi đã đủ 20 tab. */
  newTab: () => boolean;
  closeTab: (id: string) => void;
  /** Chuyển sang tab thứ `n` (1-based) nếu có. */
  switchTo: (n: number) => void;
  activate: (id: string) => void;
  /** Thêm hàng vừa tra vào tab đang mở; trả `key` của dòng, `null` khi tab đang khoá. */
  addLookup: (hit: SaleLookup) => string | null;
  updateLine: (key: string, patch: LinePatch) => boolean;
  setUnit: (key: string, unitId: string) => boolean;
  removeLine: (key: string) => boolean;
  setCustomer: (c: TabCustomer | undefined) => boolean;
  setDiscount: (d: Discount | undefined) => boolean;
  setNote: (note: string) => boolean;
  /** Gắn lỗi từ máy chính vào các dòng của tab đang mở theo `product_id` (hoặc `#<chỉ số>`). */
  setLineErrors: (errors: Record<string, string>, tabId?: string) => void;
  /**
   * Cập nhật giá bán mới cho các dòng của tab `tabId` theo kết quả tra lại (`key` dòng → kết quả
   * tra, hoặc chuỗi lỗi khi tra không được), kể cả khi tab đang khoá. Dòng đổi giá được ghi chú
   * giá cũ. Trả số dòng đã đổi giá.
   */
  refreshPrices: (tabId: string, hits: Record<string, SaleLookup | string>) => number;
  markSending: (tabId: string, body: CheckoutRequest) => void;
  markUnknown: (tabId: string) => void;
  markIdle: (tabId: string) => void;
}

/**
 * Dòng với giá bán mới `price` của đơn vị: đơn giá đi theo giá bán, trừ khi người bán đã sửa đơn
 * giá (khác giá bán cũ) hoặc dòng tem cân ghi giá (thành tiền cố định).
 */
function withListPrice(l: CartLine, price: number): CartLine {
  const followsList = l.fixed_total === undefined && l.unit_price === l.list_price;
  return { ...l, list_price: price, unit_price: followsList ? price : l.unit_price };
}

function blankTab(no: number): PosTab {
  return {
    id: uuid7(),
    no,
    createdAt: new Date().toISOString(),
    lines: [],
    note: '',
    submit: 'idle',
  };
}

/** Số nhỏ nhất chưa dùng, để tab hiện "Hoá đơn 1, 2, …" gọn. */
function freeNo(tabs: readonly PosTab[]): number {
  const used = new Set(tabs.map((t) => t.no));
  let n = 1;
  while (used.has(n)) n++;
  return n;
}

/** Trạng thái ban đầu: một tab trống (cũng dùng để đặt lại trong test). */
export function freshPosState(): Pick<PosState, 'tabs' | 'activeId'> {
  const t = blankTab(1);
  return { tabs: [t], activeId: t.id };
}

export function activeTab(s: Pick<PosState, 'tabs' | 'activeId'>): PosTab {
  return s.tabs.find((t) => t.id === s.activeId) ?? s.tabs[0]!;
}

export const usePosStore = create<PosState>()(
  persist(
    (set, get) => {
      /** Sửa tab `id` (mặc định tab đang mở) nếu tab không khoá; trả `false` nếu bị từ chối. */
      function edit(fn: (t: PosTab) => PosTab | null, id?: string): boolean {
        const s = get();
        const target = id ? s.tabs.find((t) => t.id === id) : activeTab(s);
        if (!target || target.submit !== 'idle') return false;
        const next = fn(target);
        if (!next) return false;
        set({ tabs: s.tabs.map((t) => (t.id === target.id ? next : t)) });
        return true;
      }

      function setSubmit(tabId: string, patch: Partial<PosTab>) {
        set((s) => ({ tabs: s.tabs.map((t) => (t.id === tabId ? { ...t, ...patch } : t)) }));
      }

      function editLine(key: string, fn: (l: CartLine) => CartLine | null): boolean {
        return edit((t) => {
          const line = t.lines.find((l) => l.key === key);
          const next = line && fn(line);
          if (!next) return null;
          return { ...t, lines: t.lines.map((l) => (l.key === key ? next : l)) };
        });
      }

      return {
        ...freshPosState(),
        newTab: () => {
          const s = get();
          if (s.tabs.length >= MAX_TABS) return false;
          const t = blankTab(freeNo(s.tabs));
          set({ tabs: [...s.tabs, t], activeId: t.id });
          return true;
        },
        closeTab: (id) => {
          const s = get();
          const idx = s.tabs.findIndex((t) => t.id === id);
          if (idx < 0) return;
          const rest = s.tabs.filter((t) => t.id !== id);
          if (rest.length === 0) {
            set(freshPosState());
            return;
          }
          const activeId =
            s.activeId === id ? rest[Math.min(idx, rest.length - 1)]!.id : s.activeId;
          set({ tabs: rest, activeId });
        },
        switchTo: (n) => {
          const t = get().tabs[n - 1];
          if (t) set({ activeId: t.id });
        },
        activate: (id) => {
          if (get().tabs.some((t) => t.id === id)) set({ activeId: id });
        },
        addLookup: (hit) => {
          let key: string | null = null;
          const ok = edit((t) => {
            const unit = hit.unit;
            if (!hit.scale) {
              const same = t.lines.find(
                (l) =>
                  l.product_id === hit.product_id && l.unit_id === unit.unit_id && !l.scale_code,
              );
              if (same) {
                key = same.key;
                // Tra lại lấy giá bán hiện tại: hoá đơn chờ lâu không giữ giá cũ.
                const merged: CartLine = {
                  ...withListPrice(same, unit.sale_price),
                  qty_milli: same.qty_milli + 1000,
                  sellable_milli: hit.sellable_qty_milli,
                  units: hit.units,
                  error: undefined,
                };
                return { ...t, lines: t.lines.map((l) => (l.key === same.key ? merged : l)) };
              }
            }
            const line: CartLine = {
              key: uuid7(),
              product_id: hit.product_id,
              sku: hit.sku,
              name: hit.name,
              base_unit: hit.base_unit,
              unit_id: unit.unit_id,
              unit_name: unit.name,
              factor_milli: unit.factor_milli,
              units: hit.units,
              qty_milli: hit.scale ? hit.scale.qty_milli : 1000,
              list_price: unit.sale_price,
              unit_price: unit.sale_price,
              track_lot: hit.track_lot,
              sellable_milli: hit.sellable_qty_milli,
            };
            if (hit.scale) {
              line.scale_code = hit.scale.code;
              if (hit.scale.amount != null) line.fixed_total = hit.scale.amount;
            }
            key = line.key;
            return { ...t, lines: [...t.lines, line] };
          });
          return ok ? key : null;
        },
        updateLine: (key, patch) =>
          editLine(key, (l) => {
            const next = { ...l, ...patch, error: undefined };
            // Dòng mã cân: SL theo tem; tem ghi giá: không đổi đơn giá.
            if (l.scale_code) next.qty_milli = l.qty_milli;
            if (l.fixed_total !== undefined) next.unit_price = l.unit_price;
            if ('discount' in patch && patch.discount === undefined) delete next.discount;
            return next;
          }),
        setUnit: (key, unitId) =>
          editLine(key, (l) => {
            if (l.scale_code) return null;
            const u = l.units.find((x) => x.unit_id === unitId);
            if (!u) return null;
            return {
              ...l,
              unit_id: u.unit_id,
              unit_name: u.name,
              factor_milli: u.factor_milli,
              list_price: u.sale_price,
              unit_price: u.sale_price,
              error: undefined,
            };
          }),
        removeLine: (key) =>
          edit((t) =>
            t.lines.some((l) => l.key === key)
              ? { ...t, lines: t.lines.filter((l) => l.key !== key) }
              : null,
          ),
        setCustomer: (c) =>
          edit((t) => {
            const next = { ...t, customer: c };
            if (!c) delete next.customer;
            return next;
          }),
        setDiscount: (d) =>
          edit((t) => {
            const next = { ...t, discount: d };
            if (!d) delete next.discount;
            return next;
          }),
        setNote: (note) => edit((t) => ({ ...t, note })),
        setLineErrors: (errors, tabId) => {
          const s = get();
          const id = tabId ?? s.activeId;
          set({
            tabs: s.tabs.map((t) =>
              t.id !== id
                ? t
                : {
                    ...t,
                    lines: t.lines.map((l, i) => ({
                      ...l,
                      error: errors[l.product_id] ?? errors[`#${i}`] ?? l.error,
                    })),
                  },
            ),
          });
        },
        refreshPrices: (tabId, hits) => {
          let changed = 0;
          set((s) => ({
            tabs: s.tabs.map((t) => {
              if (t.id !== tabId) return t;
              const lines = t.lines.map((l) => {
                const hit = hits[l.key];
                if (hit === undefined) return l;
                if (typeof hit === 'string') return { ...l, error: hit };
                const next: CartLine = {
                  ...l,
                  units: hit.units,
                  sellable_milli: hit.sellable_qty_milli,
                };
                if (hit.unit.sale_price === l.list_price) return next;
                changed++;
                return {
                  ...withListPrice(next, hit.unit.sale_price),
                  error: vi.pos.priceChangedLine(
                    formatVnd(l.list_price),
                    formatVnd(hit.unit.sale_price),
                  ),
                };
              });
              return { ...t, lines };
            }),
          }));
          return changed;
        },
        markSending: (tabId, body) => setSubmit(tabId, { submit: 'sending', pendingBody: body }),
        markUnknown: (tabId) => setSubmit(tabId, { submit: 'unknown', wasUnknown: true }),
        markIdle: (tabId) =>
          set((s) => ({
            tabs: s.tabs.map((t) => {
              if (t.id !== tabId) return t;
              const next: PosTab = { ...t, submit: 'idle' };
              delete next.pendingBody;
              delete next.wasUnknown;
              return next;
            }),
          })),
      };
    },
    {
      name: POS_STORAGE_KEY,
      version: 1,
      partialize: (s) => ({ tabs: s.tabs, activeId: s.activeId }),
      merge: (persisted, current) => {
        const p = persisted as Partial<Pick<PosState, 'tabs' | 'activeId'>> | undefined;
        if (!p?.tabs || p.tabs.length === 0) return current;
        // Đang gửi lúc tắt ứng dụng: không biết máy chính đã ghi chưa → khoá chờ "Thử lại".
        const tabs = p.tabs.map((t) =>
          t.submit === 'sending' ? { ...t, submit: 'unknown' as const, wasUnknown: true } : t,
        );
        const activeId = tabs.some((t) => t.id === p.activeId) ? p.activeId! : tabs[0]!.id;
        return { ...current, tabs, activeId };
      },
    },
  ),
);
