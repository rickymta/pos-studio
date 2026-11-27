import { formatVnd, parseVnd } from '@/lib/format';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';

export type SaleUnit = components['schemas']['SaleUnitDto'];
export type CheckoutRequest = components['schemas']['CheckoutRequest'];
export type CheckoutLineRequest = components['schemas']['CheckoutLineRequest'];
export type Customer = components['schemas']['CustomerDto'];

/** Giảm giá: `amount` là VND, `percent` là phần trăm nguyên 0–100 (S5). */
export interface Discount {
  kind: 'amount' | 'percent';
  value: number;
}

/** Khách của hoá đơn (bản chụp lúc chọn, đủ để hiện và gửi `customer_id`). */
export type TabCustomer = Pick<Customer, 'id' | 'code' | 'name' | 'phone' | 'debt_balance'>;

export interface CartLine {
  key: string;
  product_id: string;
  sku: string;
  name: string;
  base_unit: string;
  unit_id: string;
  unit_name: string;
  factor_milli: number;
  /** Các đơn vị bán của hàng. */
  units: SaleUnit[];
  /** Số lượng theo đơn vị của dòng × 1000. */
  qty_milli: number;
  /** Giá bán của đơn vị. */
  list_price: number;
  unit_price: number;
  discount?: Discount;
  /** Mã cân đã quét: SL khớp tem, không đổi SL / đơn vị. */
  scale_code?: string;
  /** Thành tiền in trên tem cân ghi giá: không đổi đơn giá. */
  fixed_total?: number;
  track_lot: boolean;
  /** Tồn bán được lúc tra, theo đơn vị cơ bản × 1000. */
  sellable_milli: number;
  /** Lỗi từ máy chính lúc thanh toán (`STOCK_INSUFFICIENT`, `LOT_EXPIRED`, …). */
  error?: string;
}

export type SubmitState = 'idle' | 'sending' | 'unknown';

export interface PosTab {
  /** UUID v7 sinh khi mở tab; là `id` của hoá đơn gửi lên (idempotent). */
  id: string;
  /** Số thứ tự hiện trên tab ("Hoá đơn 1"). */
  no: number;
  createdAt: string;
  customer?: TabCustomer;
  lines: CartLine[];
  discount?: Discount;
  note: string;
  submit: SubmitState;
  /** Body đã gửi; "Thử lại" gửi lại đúng body này. */
  pendingBody?: CheckoutRequest;
  /**
   * Tab đã từng ở trạng thái chưa rõ kết quả: hoá đơn có thể đã ghi, nên lỗi đăng nhập / quyền
   * (401/403) lúc "Thử lại" vẫn giữ khoá.
   */
  wasUnknown?: boolean;
}

/** Chia làm tròn nửa ra xa số 0, như `costing::round_div` (tính bằng BigInt để không tràn). */
export function roundDiv(num: bigint, den: bigint): number {
  const neg = num < 0n !== den < 0n;
  const n = num < 0n ? -num : num;
  const d = den < 0n ? -den : den;
  const q = (2n * n + d) / (2n * d);
  return Number(neg ? -q : q);
}

export function grossLine(qtyMilli: number, unitPrice: number): number {
  return roundDiv(BigInt(qtyMilli) * BigInt(unitPrice), 1000n);
}

export function discountAmount(gross: number, d: Discount | undefined): number {
  if (!d) return 0;
  if (d.kind === 'amount') return d.value;
  return roundDiv(BigInt(gross) * BigInt(d.value), 100n);
}

export function cartTotals(
  lines: readonly { gross: number; discount: number }[],
  invoiceDiscount: Discount | undefined,
): { subtotal: number; discount: number; total: number } {
  const subtotal = lines.reduce((s, l) => s + l.gross - l.discount, 0);
  const discount = discountAmount(subtotal, invoiceDiscount);
  return { subtotal, discount, total: subtotal - discount };
}

/**
 * Số tiền giảm tối đa của `capPct`% trên `gross`, làm tròn như giảm theo % (`cap_amount` của máy
 * chính): giảm đúng `capPct`% luôn lọt trần dù phần làm tròn lên.
 */
export function capAmount(gross: number, capPct: number): number {
  return roundDiv(BigInt(gross) * BigInt(capPct), 100n);
}

/**
 * Tổng giảm (dòng + cả đơn) không vượt trần: `capPct`% tổng tiền gốc, hoặc tổng trần từng dòng
 * nếu lớn hơn (như `cap_total` của máy chính).
 */
export function withinCap(a: {
  grosses: readonly number[];
  discountSum: number;
  capPct: number;
}): boolean {
  const whole = capAmount(
    a.grosses.reduce((s, g) => s + g, 0),
    a.capPct,
  );
  const perLine = a.grosses.reduce((s, g) => s + capAmount(g, a.capPct), 0);
  return a.discountSum <= Math.max(whole, perLine);
}

const STEPS = [10_000, 20_000, 50_000, 100_000, 200_000, 500_000];

/** Gợi ý tiền khách đưa: đúng tổng, rồi làm tròn lên các mệnh giá; tăng dần, tối đa 5 mức. */
export function changeSuggestions(total: number): number[] {
  const all = [total, ...STEPS.map((s) => Math.ceil(total / s) * s)];
  return [...new Set(all)].sort((a, b) => a - b).slice(0, 5);
}

export function settle(total: number, cash: number, transfer: number) {
  const paid = cash + transfer;
  return { change: Math.max(0, paid - total), debt: Math.max(0, total - paid) };
}

/** `"10%"` → phần trăm, `"5.000"` → số tiền; trống / 0 → `null`; sai → `'invalid'`. */
export function parseDiscount(text: string): Discount | null | 'invalid' {
  const t = text.trim();
  if (t === '') return null;
  const pct = /^(\d{1,3})\s*%$/.exec(t);
  if (pct) {
    const v = Number(pct[1]);
    if (v > 100) return 'invalid';
    return v === 0 ? null : { kind: 'percent', value: v };
  }
  const v = parseVnd(t);
  if (v === null) return 'invalid';
  return v === 0 ? null : { kind: 'amount', value: v };
}

export function discountText(d: Discount | undefined): string {
  if (!d) return '';
  return d.kind === 'percent' ? `${d.value}%` : formatVnd(d.value).replace(/đ$/, '');
}

export function lineView(l: CartLine): { gross: number; discount: number; total: number } {
  const gross = l.fixed_total ?? grossLine(l.qty_milli, l.unit_price);
  const discount = discountAmount(gross, l.discount);
  return { gross, discount, total: gross - discount };
}

/** Lỗi nhập trên dòng (chặn thanh toán), hoặc `null`. */
export function lineIssue(l: CartLine, capPct: number): string | null {
  if (l.qty_milli <= 0) return vi.pos.line.qtyPositive;
  const { gross, discount } = lineView(l);
  if (discount > gross) return vi.pos.line.discountOverTotal;
  const over =
    l.discount?.kind === 'percent'
      ? l.discount.value > capPct
      : discount > capAmount(gross, capPct);
  if (over) return vi.pos.discountCap(capPct);
  return null;
}

/** Vượt tồn bán được (cảnh báo vàng, không chặn: máy chính quyết định). */
export function overStock(l: CartLine): boolean {
  return roundDiv(BigInt(l.qty_milli) * BigInt(l.factor_milli), 1000n) > l.sellable_milli;
}

export interface TabSummary {
  grossSum: number;
  lineDiscounts: number;
  subtotal: number;
  /** Giảm giá cả đơn (VND). */
  discount: number;
  total: number;
  /** Tổng giảm trong trần của người bán. */
  capOk: boolean;
  /** Có dòng lỗi nhập. */
  hasErrors: boolean;
}

export function tabSummary(t: PosTab, capPct: number): TabSummary {
  const views = t.lines.map(lineView);
  const grosses = views.map((v) => v.gross);
  const grossSum = grosses.reduce((s, g) => s + g, 0);
  const lineDiscounts = views.reduce((s, v) => s + v.discount, 0);
  const { subtotal, discount, total } = cartTotals(views, t.discount);
  return {
    grossSum,
    lineDiscounts,
    subtotal,
    discount,
    total,
    capOk:
      discount <= subtotal && withinCap({ grosses, discountSum: lineDiscounts + discount, capPct }),
    hasErrors: t.lines.some((l) => lineIssue(l, capPct) !== null),
  };
}

export function toCheckoutRequest(
  t: PosTab,
  pay: { paid_cash: number; paid_transfer: number },
): CheckoutRequest {
  const lines = t.lines.map((l): CheckoutLineRequest => {
    const out: CheckoutLineRequest = {
      product_id: l.product_id,
      unit_id: l.unit_id,
      qty_milli: l.qty_milli,
    };
    if (l.fixed_total === undefined && l.unit_price !== l.list_price) out.unit_price = l.unit_price;
    if (l.discount) out.discount = { ...l.discount };
    if (l.scale_code) out.scale_code = l.scale_code;
    return out;
  });
  const req: CheckoutRequest = {
    id: t.id,
    lines,
    paid_cash: pay.paid_cash,
    paid_transfer: pay.paid_transfer,
    // Máy chính so với tổng tự tính: giá đổi lúc hoá đơn chờ thì `PRICE_CHANGED`, không ghi gì.
    expected_total: cartTotals(t.lines.map(lineView), t.discount).total,
  };
  if (t.customer) req.customer_id = t.customer.id;
  if (t.discount) req.discount = { ...t.discount };
  const note = t.note.trim();
  if (note) req.note = note;
  return req;
}
