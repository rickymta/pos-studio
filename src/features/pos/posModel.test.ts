import {
  capAmount,
  cartTotals,
  changeSuggestions,
  discountAmount,
  discountText,
  grossLine,
  lineIssue,
  lineView,
  parseDiscount,
  roundDiv,
  settle,
  tabSummary,
  toCheckoutRequest,
  withinCap,
} from './posModel';
import { cartLine, tab } from './pos.fixtures';

describe('posModel', () => {
  it('làm tròn nửa ra xa số 0 như backend', () => {
    expect(roundDiv(5n, 10n)).toBe(1);
    expect(roundDiv(4n, 10n)).toBe(0);
    expect(roundDiv(-5n, 10n)).toBe(-1);
    expect(roundDiv(15n, 10n)).toBe(2);
  });

  it('thành tiền dòng, giảm giá, tổng hoá đơn', () => {
    expect(grossLine(1500, 15000)).toBe(22500);
    expect(grossLine(333, 10001)).toBe(3330); // 3330,333 → 3330
    expect(grossLine(1_000_000, 1_000_000_000_000)).toBe(1e15); // không tràn số
    expect(discountAmount(100000, { kind: 'percent', value: 10 })).toBe(10000);
    expect(discountAmount(33335, { kind: 'percent', value: 10 })).toBe(3334);
    expect(discountAmount(100000, { kind: 'amount', value: 5000 })).toBe(5000);
    expect(discountAmount(100000, undefined)).toBe(0);
    expect(
      cartTotals(
        [
          { gross: 100000, discount: 10000 },
          { gross: 200000, discount: 0 },
        ],
        { kind: 'amount', value: 30000 },
      ),
    ).toEqual({ subtotal: 290000, discount: 30000, total: 260000 });
    // Giảm % cả đơn tính trên tổng sau giảm dòng.
    expect(
      cartTotals([{ gross: 100000, discount: 10000 }], { kind: 'percent', value: 10 }),
    ).toEqual({ subtotal: 90000, discount: 9000, total: 81000 });
  });

  it('trần giảm giá', () => {
    expect(withinCap({ grosses: [300000], discountSum: 30001, capPct: 10 })).toBe(false);
    expect(withinCap({ grosses: [300000], discountSum: 30000, capPct: 10 })).toBe(true);
    expect(withinCap({ grosses: [], discountSum: 0, capPct: 0 })).toBe(true);
  });

  it('trần giảm giá cho phép phần làm tròn của giảm theo % (giống máy chính)', () => {
    // 10% của 12.345 = 1.234,5 → 1.235.
    expect(capAmount(12345, 10)).toBe(1235);
    const at = (discount: { kind: 'percent' | 'amount'; value: number }) =>
      lineIssue(cartLine({ list_price: 12345, unit_price: 12345, discount }), 10);
    expect(at({ kind: 'percent', value: 10 })).toBeNull();
    expect(at({ kind: 'percent', value: 11 })).toMatch(/10%/);
    expect(at({ kind: 'amount', value: 1235 })).toBeNull();
    expect(at({ kind: 'amount', value: 1236 })).toMatch(/10%/);
    expect(withinCap({ grosses: [12345], discountSum: 1235, capPct: 10 })).toBe(true);
    expect(withinCap({ grosses: [12345], discountSum: 1236, capPct: 10 })).toBe(false);
    // Hai dòng, mỗi dòng 10%: 2.470 > round(10% × 24.690) = 2.469 vẫn lọt (tổng trần từng dòng).
    expect(withinCap({ grosses: [12345, 12345], discountSum: 2470, capPct: 10 })).toBe(true);
    expect(withinCap({ grosses: [12345, 12345], discountSum: 2471, capPct: 10 })).toBe(false);
    const two = tab([
      cartLine({ list_price: 12345, unit_price: 12345, discount: { kind: 'percent', value: 10 } }),
      cartLine({
        key: 'k2',
        list_price: 12345,
        unit_price: 12345,
        discount: { kind: 'percent', value: 10 },
      }),
    ]);
    expect(tabSummary(two, 10)).toMatchObject({ capOk: true, hasErrors: false, total: 22220 });
    expect(tabSummary({ ...two, discount: { kind: 'amount', value: 1 } }, 10).capOk).toBe(false);
    // Cả đơn 10% trên 12.345.
    const header = tab([cartLine({ list_price: 12345, unit_price: 12345 })], {
      discount: { kind: 'percent', value: 10 },
    });
    expect(tabSummary(header, 10)).toMatchObject({ capOk: true, discount: 1235 });
  });

  it('gợi ý tiền khách đưa', () => {
    expect(changeSuggestions(137000)).toEqual([137000, 140000, 150000, 200000, 500000]);
    expect(changeSuggestions(500000)).toEqual([500000, 600000]);
    expect(changeSuggestions(9000)).toEqual([9000, 10000, 20000, 50000, 100000]);
  });

  it('tiền thối và tiền nợ', () => {
    expect(settle(300000, 50000, 100000)).toEqual({ change: 0, debt: 150000 });
    expect(settle(137000, 200000, 0)).toEqual({ change: 63000, debt: 0 });
    expect(settle(100000, 0, 100000)).toEqual({ change: 0, debt: 0 });
  });

  it('nhập giảm giá dạng "10%" hoặc "5.000"', () => {
    expect(parseDiscount('10%')).toEqual({ kind: 'percent', value: 10 });
    expect(parseDiscount(' 5.000 ')).toEqual({ kind: 'amount', value: 5000 });
    expect(parseDiscount('')).toBeNull();
    expect(parseDiscount('0')).toBeNull();
    expect(parseDiscount('101%')).toBe('invalid');
    expect(parseDiscount('1,5%')).toBe('invalid');
    expect(parseDiscount('abc')).toBe('invalid');
    expect(discountText({ kind: 'percent', value: 10 })).toBe('10%');
    expect(discountText({ kind: 'amount', value: 5000 })).toBe('5.000');
    expect(discountText(undefined)).toBe('');
  });

  it('dòng tem cân ghi giá lấy thành tiền trên tem', () => {
    const l = cartLine({ qty_milli: 333, fixed_total: 3333, scale_code: '2000123003333' });
    expect(lineView(l)).toEqual({ gross: 3333, discount: 0, total: 3333 });
  });

  it('lỗi dòng: vượt trần, vượt thành tiền; cảnh báo vượt tồn', () => {
    const line = cartLine({ qty_milli: 2000, discount: { kind: 'percent', value: 11 } });
    expect(lineIssue(line, 10)).toMatch(/10%/);
    expect(lineIssue(cartLine({ discount: { kind: 'amount', value: 10001 } }), 100)).toBeTruthy();
    expect(lineIssue(cartLine({ discount: { kind: 'percent', value: 10 } }), 10)).toBeNull();
    expect(lineIssue(cartLine({ qty_milli: 0 }), 10)).toBeTruthy();
  });

  it('tổng hợp tab: kiểm tra trần cả đơn (dòng + đơn) so với tổng gốc', () => {
    const t = tab(
      [
        cartLine({ qty_milli: 10000, discount: { kind: 'percent', value: 5 } }),
        cartLine({ key: 'k2', product_id: 'p2', qty_milli: 10000 }),
      ],
      { discount: { kind: 'amount', value: 15000 } },
    );
    const s = tabSummary(t, 10);
    expect(s.grossSum).toBe(200000);
    expect(s.subtotal).toBe(195000);
    expect(s.total).toBe(180000);
    expect(s.capOk).toBe(true); // 5000 + 15000 = 20000 = 10% của 200000
    expect(tabSummary({ ...t, discount: { kind: 'amount', value: 15001 } }, 10).capOk).toBe(false);
    expect(s.hasErrors).toBe(false);
  });

  it('toCheckoutRequest: bỏ unit_price khi bằng giá bán, gửi mã cân và giảm giá', () => {
    const t = tab(
      [
        cartLine({ qty_milli: 2000, discount: { kind: 'amount', value: 1000 } }),
        cartLine({
          key: 'k2',
          product_id: 'p2',
          unit_id: 'u9',
          qty_milli: 500,
          unit_price: 12000,
        }),
        cartLine({
          key: 'k3',
          product_id: 'p3',
          qty_milli: 333,
          fixed_total: 3333,
          scale_code: '2000123003333',
        }),
      ],
      {
        customer: { id: 'c1', code: 'KH000001', name: 'An', phone: '0901', debt_balance: 0 },
        discount: { kind: 'percent', value: 5 },
        note: ' ghi chú ',
      },
    );
    expect(toCheckoutRequest(t, { paid_cash: 50000, paid_transfer: 0 })).toEqual({
      id: t.id,
      customer_id: 'c1',
      discount: { kind: 'percent', value: 5 },
      note: 'ghi chú',
      paid_cash: 50000,
      paid_transfer: 0,
      // 19.000 + 6.000 + 3.333 = 28.333; giảm 5% = 1.417.
      expected_total: 26916,
      lines: [
        {
          product_id: 'p1',
          unit_id: 'u1',
          qty_milli: 2000,
          discount: { kind: 'amount', value: 1000 },
        },
        { product_id: 'p2', unit_id: 'u9', qty_milli: 500, unit_price: 12000 },
        { product_id: 'p3', unit_id: 'u1', qty_milli: 333, scale_code: '2000123003333' },
      ],
    });
  });
});
