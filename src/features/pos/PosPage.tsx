import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ArrowLeftRight, Lock, Plus, Settings2, X } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useNavigate } from 'react-router';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { ConnectionBanner } from '@/components/ConnectionBanner';
import { ProductPicker } from '@/components/ProductPicker';
import type { PickHit } from '@/components/ProductPicker';
import { Toaster } from '@/components/Toaster';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, definitelyNotSaved, errorMessage, isOffline } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { invalidateSales } from '@/lib/api/invalidate';
import type { components } from '@/lib/api/schema';
import { formatDateTime, formatQty, formatVnd } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { CustomerBox } from './CustomerBox';
import { DiscountDialog } from './DiscountDialog';
import { LineTable } from './LineTable';
import { OpenShiftDialog } from './OpenShiftDialog';
import { PaymentDialog } from './PaymentDialog';
import type { Payment } from './PaymentDialog';
import { SwitchCashierDialog } from './SwitchCashierDialog';
import { tabSummary, toCheckoutRequest } from './posModel';
import type { CheckoutRequest } from './posModel';
import { printErrorMessage, printInvoice } from './printing';
import { activeTab, usePosStore } from './posStore';
import { usePosHotkeys } from './usePosHotkeys';

type SaleLookup = components['schemas']['SaleLookupDto'];
type Shift = components['schemas']['ShiftDto'];
type Invoice = components['schemas']['InvoiceDto'];
type Me = components['schemas']['MeResponse'];

const t = vi.pos;

type DialogKind = 'pay' | 'discount' | 'switch' | 'close' | 'customer' | 'discard';

/** Field lỗi của dòng: `lines[2].qty_milli` → 2. */
const LINE_FIELD = /^lines\[(\d+)\]/;

/** Màn bán hàng toàn màn hình, ưu tiên bàn phím (spec 9.2). */
export function PosPage() {
  const api = useApi();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const permissions = useSession((s) => s.permissions);
  const has = useCallback((p: string) => permissions.includes(p), [permissions]);
  const user = useSession((s) => s.user);
  const sessionToken = useSession((s) => s.sessionToken);
  const cap = useSession((s) => s.discountMaxPct) ?? 0;

  const tabs = usePosStore((s) => s.tabs);
  const tab = usePosStore(activeTab);
  const summary = useMemo(() => tabSummary(tab, cap), [tab, cap]);
  const locked = tab.submit !== 'idle';
  // Mất kết nối máy chính: không mở / xác nhận thanh toán (N10); tab đang soạn vẫn giữ.
  const writeLocked = useWriteLock();

  const [dialog, setDialog] = useState<DialogKind | null>(null);
  const [closing, setClosing] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const customerRef = useRef<HTMLInputElement>(null);

  // Màn này nằm ngoài Layout: tự nạp lại quyền và mức giảm giá (kể cả sau khi đổi thu ngân).
  const me = useQuery({
    queryKey: ['me', sessionToken],
    queryFn: () => api.get<Me>('/api/v1/auth/me'),
  });
  useEffect(() => {
    if (me.data) useSession.getState().setMe(me.data);
  }, [me.data]);

  const canShift = has('cash.shift');
  const shift = useQuery({
    queryKey: ['shift-current'],
    queryFn: () => api.get<Shift | null>('/api/v1/shifts/current'),
    enabled: canShift,
  });
  const needShift = canShift && shift.isSuccess && shift.data === null;
  const blocked = needShift || dialog !== null;

  const focusSearch = useCallback(() => {
    // Sau khi hộp thoại đóng / render xong.
    setTimeout(() => searchRef.current?.focus(), 0);
  }, []);

  const selectedKey = tab.lines.some((l) => l.key === selected) ? selected : null;

  // ===== Thêm hàng =====

  const addHit = useCallback((hit: SaleLookup) => {
    const key = usePosStore.getState().addLookup(hit);
    if (key) setSelected(key);
    else toast.error(t.lockedEdit);
  }, []);

  /** Tra theo mã quét / gõ; `false` khi mã không có (ô tìm báo lỗi hoặc chọn gợi ý). */
  const lookupCode = useCallback(
    async (code: string): Promise<boolean> => {
      try {
        addHit(await api.get<SaleLookup>('/api/v1/sales/lookup', { code }));
        return true;
      } catch (e) {
        if (e instanceof ApiError && e.code === 'NOT_FOUND') return false;
        toast.error(errorMessage(e));
        return true;
      }
    },
    [api, addHit],
  );

  async function lookupProduct(hit: PickHit) {
    try {
      addHit(
        await api.get<SaleLookup>('/api/v1/sales/lookup', {
          product_id: hit.product_id,
          unit_id: hit.unit_id,
        }),
      );
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  // ===== Thanh toán =====

  function applyCheckoutError(tabId: string, e: ApiError) {
    const d = (e.details ?? {}) as Record<string, unknown>;
    const pid = typeof d.product_id === 'string' ? d.product_id : undefined;
    const st = usePosStore.getState();
    if (e.code === 'STOCK_INSUFFICIENT' && pid) {
      const line = st.tabs.find((x) => x.id === tabId)?.lines.find((l) => l.product_id === pid);
      const available = typeof d.available_milli === 'number' ? d.available_milli : 0;
      st.setLineErrors({ [pid]: t.stockShort(formatQty(available, line?.base_unit ?? '')) }, tabId);
      toast.error(e.message);
      return;
    }
    if (e.code === 'LOT_EXPIRED' && pid) {
      st.setLineErrors({ [pid]: t.lotExpired }, tabId);
      toast.error(e.message);
      return;
    }
    const field = typeof d.field === 'string' ? d.field : '';
    const m = LINE_FIELD.exec(field);
    if (m) {
      const reason = typeof d.reason === 'string' ? d.reason : e.message;
      st.setLineErrors({ [`#${m[1]}`]: reason }, tabId);
    }
    toast.error(errorMessage(e));
  }

  async function autoPrint(inv: Invoice, cashPaid: boolean) {
    try {
      await printInvoice(api, inv.id, { auto: true, cashPaid });
    } catch (e) {
      toast.error(t.printFailed(printErrorMessage(e)));
    }
  }

  /**
   * `PRICE_CHANGED`: máy chính không ghi gì. Tra lại giá các dòng (trừ dòng tem cân ghi giá), cập
   * nhật vào tab rồi mở khoá để thu ngân kiểm tra và thanh toán lại (cùng id tab).
   */
  async function refreshPrices(tabId: string) {
    const target = usePosStore.getState().tabs.find((x) => x.id === tabId);
    const hits: Record<string, SaleLookup | string> = {};
    await Promise.all(
      (target?.lines ?? [])
        .filter((l) => l.fixed_total === undefined)
        .map(async (l) => {
          try {
            hits[l.key] = await api.get<SaleLookup>('/api/v1/sales/lookup', {
              product_id: l.product_id,
              unit_id: l.unit_id,
            });
          } catch (e) {
            hits[l.key] = errorMessage(e);
          }
        }),
    );
    const st = usePosStore.getState();
    st.refreshPrices(tabId, hits);
    st.markIdle(tabId);
    toast.error(t.priceChanged);
  }

  /**
   * Gửi hoá đơn; lỗi mạng / 5xx: kết quả chưa rõ → khoá tab, "Thử lại" gửi lại đúng `body`.
   * `OFFLINE` (client chưa gửi) là chắc chắn chưa ghi, trừ khi lần gửi trước còn chưa rõ: khi đó
   * tab vẫn khoá (RF4).
   */
  async function send(tabId: string, body: CheckoutRequest) {
    const st = usePosStore.getState();
    const wasUnknown = st.tabs.find((x) => x.id === tabId)?.wasUnknown === true;
    st.markSending(tabId, body);
    let inv: Invoice;
    try {
      inv = await api.post<Invoice>('/api/v1/invoices', body);
    } catch (e) {
      if (wasUnknown && e instanceof ApiError && (e.status === 401 || e.status === 403)) {
        // Máy chính từ chối trước khi xem id: hoá đơn có thể đã ghi ở lần gửi trước → giữ khoá.
        st.markUnknown(tabId);
        toast.error(e.status === 401 ? t.unknown.loginAgain : t.unknown.noPermission);
      } else if (e instanceof ApiError && e.code === 'PRICE_CHANGED') {
        setDialog(null);
        await refreshPrices(tabId);
      } else if (e instanceof ApiError && definitelyNotSaved(e, wasUnknown)) {
        // Máy chính đã xét id (4xx) hoặc chưa gửi gì (`OFFLINE`, máy chính đang tắt): chưa ghi
        // gì, mở khoá để sửa / thanh toán lại khi có kết nối.
        st.markIdle(tabId);
        applyCheckoutError(tabId, e);
      } else {
        st.markUnknown(tabId);
        toast.error(isOffline(e) ? t.unknown.offline : t.unknown.toast);
      }
      setDialog(null);
      focusSearch();
      return;
    }
    usePosStore.getState().closeTab(tabId);
    setDialog(null);
    setSelected(null);
    toast.success(inv.replayed ? t.replayed(inv.code) : t.paid(inv.code));
    invalidateSales(qc);
    focusSearch();
    void autoPrint(inv, body.paid_cash > 0);
  }

  function confirmPayment(p: Payment) {
    void send(tab.id, toCheckoutRequest(tab, p));
  }

  function retry() {
    if (tab.submit !== 'unknown' || !tab.pendingBody) return;
    void send(tab.id, tab.pendingBody);
  }

  /** Bỏ tab chưa rõ kết quả (cần `sale.cancel`, đã xác nhận): chỉ xoá tab trên quầy này. */
  function discardUnknown() {
    if (tab.submit !== 'unknown' || !has('sale.cancel')) return;
    usePosStore.getState().closeTab(tab.id);
    setDialog(null);
    setSelected(null);
    toast.success(t.unknown.discarded);
    focusSearch();
  }

  function openPay() {
    if (tab.submit === 'unknown') return toast.error(t.unknown.useRetry);
    if (locked) return;
    if (writeLocked) return toast.error(vi.connection.writeLocked);
    if (tab.lines.length === 0) return toast.error(t.emptyCart);
    if (summary.hasErrors || !summary.capOk) return toast.error(t.fixErrors);
    setDialog('pay');
  }

  function openDiscount() {
    if (!has('sale.discount')) return toast.error(t.noDiscount);
    if (locked) return toast.error(t.lockedEdit);
    if (tab.lines.length === 0) return toast.error(t.emptyCart);
    setDialog('discount');
  }

  function requestClose(id: string) {
    const target = tabs.find((x) => x.id === id);
    if (!target || target.submit !== 'idle') return;
    if (target.lines.length === 0) usePosStore.getState().closeTab(id);
    else {
      setClosing(id);
      setDialog('close');
    }
  }

  usePosHotkeys(
    {
      searchProduct: () => searchRef.current?.focus(),
      searchCustomer: () => {
        if (locked) return;
        if (tab.customer) usePosStore.getState().setCustomer(undefined);
        setTimeout(() => customerRef.current?.focus(), 0);
      },
      invoiceDiscount: openDiscount,
      pay: openPay,
      newTab: () => {
        if (!usePosStore.getState().newTab()) toast.error(t.tooManyTabs);
        else focusSearch();
      },
      switchTab: (n) => {
        usePosStore.getState().switchTo(n);
        focusSearch();
      },
      moveSelection: (delta) => {
        const lines = tab.lines;
        if (lines.length === 0) return;
        const cur = lines.findIndex((l) => l.key === selectedKey);
        const next =
          cur < 0
            ? delta > 0
              ? 0
              : lines.length - 1
            : Math.min(Math.max(cur + delta, 0), lines.length - 1);
        setSelected(lines[next]!.key);
      },
      deleteSelected: () => {
        if (!selectedKey) return;
        const idx = tab.lines.findIndex((l) => l.key === selectedKey);
        if (!usePosStore.getState().removeLine(selectedKey)) return toast.error(t.lockedEdit);
        const rest = tab.lines.filter((l) => l.key !== selectedKey);
        setSelected(rest[Math.min(idx, rest.length - 1)]?.key ?? null);
      },
      escape: () => searchRef.current?.focus(),
    },
    { enabled: !blocked, navTarget: () => searchRef.current },
  );

  const canEditPrice = has('product.edit_price');
  const canDiscount = has('sale.discount');

  return (
    <div className="flex h-full flex-col bg-slate-100">
      {/* Thanh trên: tab hoá đơn chờ, ca, thu ngân */}
      <header className="flex h-12 shrink-0 items-center gap-2 border-b border-slate-200 bg-white px-3">
        <div
          role="tablist"
          aria-label={t.tabs.label}
          className="flex min-w-0 flex-1 gap-1 overflow-x-auto"
        >
          {tabs.map((x, i) => {
            const active = x.id === tab.id;
            return (
              <div
                key={x.id}
                className={`flex shrink-0 items-center rounded-t border-b-2 ${
                  active
                    ? 'border-blue-600 bg-blue-50 text-blue-700'
                    : 'border-transparent hover:bg-slate-100'
                }`}
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={active}
                  title={i < 9 ? `Ctrl+${i + 1}` : undefined}
                  onClick={() => {
                    usePosStore.getState().activate(x.id);
                    focusSearch();
                  }}
                  className="flex items-center gap-1 py-1.5 pr-1 pl-3"
                >
                  {x.submit !== 'idle' && <Lock size={12} className="text-amber-600" />}
                  {t.tabs.name(x.no)}
                  {x.lines.length > 0 && (
                    <span className="rounded bg-slate-200 px-1 text-xs text-slate-600">
                      {x.lines.length}
                    </span>
                  )}
                </button>
                <button
                  type="button"
                  aria-label={t.tabs.close(x.no)}
                  disabled={x.submit !== 'idle'}
                  onClick={() => requestClose(x.id)}
                  className="mr-1 rounded p-0.5 text-slate-400 hover:bg-slate-200 hover:text-slate-700 disabled:opacity-30"
                >
                  <X size={12} />
                </button>
              </div>
            );
          })}
          <button
            type="button"
            aria-label={t.tabs.new}
            title={`${t.tabs.new} (Ctrl+T)`}
            onClick={() => {
              if (!usePosStore.getState().newTab()) toast.error(t.tooManyTabs);
              else focusSearch();
            }}
            className="shrink-0 rounded p-1.5 text-slate-500 hover:bg-slate-100"
          >
            <Plus size={16} />
          </button>
        </div>
        <div className="flex shrink-0 items-center gap-3 text-slate-600">
          {shift.data && (
            <span title={shift.data.device_name}>
              {t.shiftSince(formatDateTime(shift.data.opened_at))}
            </span>
          )}
          <span className="font-medium text-slate-800">{user?.display_name}</span>
          <button
            type="button"
            className={`${btnSecondary} flex items-center gap-1`}
            onClick={() => setDialog('switch')}
          >
            <ArrowLeftRight size={14} />
            {t.switchCashier.button}
          </button>
          <button
            type="button"
            className={`${btnSecondary} flex items-center gap-1`}
            onClick={() => void navigate('/')}
          >
            <Settings2 size={14} />
            {t.manage}
          </button>
        </div>
      </header>
      <ConnectionBanner />

      {tab.submit === 'unknown' && (
        <div
          role="alert"
          className="flex items-center gap-3 border-b border-amber-300 bg-amber-50 px-4 py-2 text-amber-900"
        >
          <Lock size={16} />
          <span className="flex-1">{t.unknown.banner}</span>
          {has('sale.cancel') && (
            <button type="button" className={btnSecondary} onClick={() => setDialog('discard')}>
              {t.unknown.discard}
            </button>
          )}
          <button type="button" className={btnPrimary} onClick={retry}>
            {vi.common.retry}
          </button>
        </div>
      )}
      {tab.submit === 'sending' && (
        <div className="border-b border-blue-200 bg-blue-50 px-4 py-2 text-blue-800">
          {t.pay.sending}
        </div>
      )}

      <div className="flex min-h-0 flex-1">
        {/* Trái: ô tìm / quét và bảng dòng hàng */}
        <main className="flex min-w-0 flex-1 flex-col">
          <div className="shrink-0 bg-white p-3 shadow-sm">
            <ProductPicker
              mode="sale"
              inputRef={searchRef}
              disabled={blocked || locked}
              onScan={lookupCode}
              onPick={(hit) => void lookupProduct(hit)}
            />
          </div>
          <div className="min-h-0 flex-1 overflow-auto bg-white">
            <LineTable
              lines={tab.lines}
              selected={selectedKey}
              onSelect={setSelected}
              cap={cap}
              canEditPrice={canEditPrice}
              canDiscount={canDiscount}
              locked={locked}
            />
          </div>
          <div className="shrink-0 border-t border-slate-200 bg-white px-3 py-1.5 text-xs text-slate-500">
            {t.hotkeys}
          </div>
        </main>

        {/* Phải: khách, tổng tiền, thanh toán */}
        <aside className="flex w-96 shrink-0 flex-col gap-4 border-l border-slate-200 bg-white p-4">
          <CustomerBox
            key={tab.id}
            customer={tab.customer}
            onChange={(c) => {
              usePosStore.getState().setCustomer(c);
              if (c) focusSearch();
            }}
            canView={has('partner.view')}
            canCreate={has('partner.edit')}
            onDialogChange={(o) => {
              setDialog(o ? 'customer' : null);
              if (!o) focusSearch();
            }}
            disabled={locked || blocked}
            inputRef={customerRef}
          />
          <dl className="grid grid-cols-2 gap-y-2 border-t border-slate-200 pt-4 text-base">
            <dt className="text-slate-600">{t.totals.subtotal}</dt>
            <dd className="text-right tabular-nums">{formatVnd(summary.subtotal)}</dd>
            <dt>
              <button
                type="button"
                disabled={!canDiscount || locked}
                onClick={openDiscount}
                className="text-blue-700 hover:underline disabled:text-slate-500 disabled:no-underline"
              >
                {t.totals.discountF4}
              </button>
            </dt>
            <dd className="text-right tabular-nums">
              {summary.discount > 0 ? `-${formatVnd(summary.discount)}` : formatVnd(0)}
            </dd>
            <dt className="text-lg font-semibold">{t.totals.total}</dt>
            <dd className="text-right text-2xl font-bold text-blue-700 tabular-nums">
              {formatVnd(summary.total)}
            </dd>
          </dl>
          {!summary.capOk && (
            <p role="alert" className="text-red-600">
              {t.discountCap(cap)}
            </p>
          )}
          <label className="block space-y-1">
            <span className="text-slate-600">{t.note}</span>
            <input
              aria-label={t.note}
              value={tab.note}
              maxLength={500}
              disabled={locked}
              onChange={(e) => usePosStore.getState().setNote(e.target.value)}
              className={inputCls}
            />
          </label>
          <div className="mt-auto">
            <button
              type="button"
              onClick={openPay}
              disabled={locked || writeLocked || tab.lines.length === 0}
              className="w-full rounded bg-blue-600 py-4 text-lg font-semibold text-white hover:bg-blue-700 disabled:opacity-50"
            >
              {t.payButton}
            </button>
          </div>
        </aside>
      </div>

      {needShift && (
        <OpenShiftDialog
          onOpened={(s) => {
            qc.setQueryData(['shift-current'], s);
            void qc.invalidateQueries({ queryKey: ['shifts'] });
            focusSearch();
          }}
          onLeave={() => void navigate('/')}
        />
      )}
      {dialog === 'pay' && (
        <PaymentDialog
          tab={tab}
          total={summary.total}
          canDebt={has('sale.customer_debt')}
          busy={tab.submit === 'sending'}
          onConfirm={confirmPayment}
          onClose={() => {
            setDialog(null);
            focusSearch();
          }}
        />
      )}
      {dialog === 'discount' && (
        <DiscountDialog
          tab={tab}
          cap={cap}
          onApply={(d) => {
            usePosStore.getState().setDiscount(d);
            setDialog(null);
            focusSearch();
          }}
          onClose={() => {
            setDialog(null);
            focusSearch();
          }}
        />
      )}
      {dialog === 'switch' && (
        <SwitchCashierDialog
          onClose={() => {
            setDialog(null);
            focusSearch();
          }}
        />
      )}
      <ConfirmDialog
        open={dialog === 'close' && closing !== null}
        title={t.tabs.confirmCloseTitle}
        body={t.tabs.confirmCloseBody}
        confirmLabel={t.tabs.confirmClose}
        danger
        onConfirm={() => {
          if (closing) usePosStore.getState().closeTab(closing);
          setClosing(null);
          setDialog(null);
          focusSearch();
        }}
        onCancel={() => {
          setClosing(null);
          setDialog(null);
          focusSearch();
        }}
      />
      <ConfirmDialog
        open={dialog === 'discard' && tab.submit === 'unknown'}
        title={t.unknown.discardTitle}
        body={t.unknown.discardBody}
        confirmLabel={t.unknown.discardConfirm}
        danger
        onConfirm={discardUnknown}
        onCancel={() => {
          setDialog(null);
          focusSearch();
        }}
      />
      <Toaster />
    </div>
  );
}
