import { cashRefLink, diffView } from '@/features/cash/cashModel';
import { bankByBin } from './banks';
import { ean13CheckDigit, parseScale, toAccountName } from './salesSettingsModel';
import type { ScaleSettings } from './salesSettingsModel';

const SCALE: ScaleSettings = {
  enabled: true,
  prefixes: ['20', '21'],
  plu_len: 5,
  value_kind: 'weight',
  value_decimals: 3,
};

const withCheck = (first12: string) => first12 + String(ean13CheckDigit(first12));

describe('parseScale', () => {
  it('đọc khối lượng và thành tiền giống máy chính', () => {
    expect(ean13CheckDigit('400638133393')).toBe(1);
    expect(parseScale(withCheck('200012301234'), SCALE)).toEqual({
      kind: 'weight',
      plu: '00123',
      qtyMilli: 1234,
    });
    expect(parseScale(withCheck('210012301234'), { ...SCALE, value_decimals: 0 })).toEqual({
      kind: 'weight',
      plu: '00123',
      qtyMilli: 1234000,
    });
    // Tem ghi giá: 4 chữ số giá trị, 1 chữ số thập phân → 123,5 → làm tròn 124đ.
    expect(
      parseScale(withCheck('201234001235'), {
        ...SCALE,
        plu_len: 6,
        value_kind: 'price',
        value_decimals: 1,
      }),
    ).toEqual({ kind: 'price', plu: '123400', amount: 124 });
  });

  it('không phải mã cân hoặc sai số kiểm tra', () => {
    const code = withCheck('200012301234');
    expect(parseScale(code, { ...SCALE, enabled: false })).toEqual({ kind: 'not_scale' });
    expect(parseScale(code, { ...SCALE, prefixes: ['22'] })).toEqual({ kind: 'not_scale' });
    expect(parseScale('12345', SCALE)).toEqual({ kind: 'not_scale' });
    const bad = code.slice(0, 12) + String((Number(code[12]) + 1) % 10);
    expect(parseScale(bad, SCALE)).toEqual({ kind: 'bad_check' });
  });
});

describe('VietQR và sổ quỹ', () => {
  it('tên chủ tài khoản bỏ dấu, in hoa; BIN tra ra ngân hàng', () => {
    expect(toAccountName('Nguyễn Văn Đức')).toBe('NGUYEN VAN DUC');
    expect(bankByBin(' 970436 ')?.name).toBe('Vietcombank');
    expect(bankByBin('970999')).toBeUndefined();
  });

  it('cashRefLink: hoá đơn, trả hàng, khách, ca; diffView: đỏ thiếu, xanh thừa', () => {
    expect(cashRefLink('invoice', 'i1')).toBe('/invoices/i1');
    expect(cashRefLink('sale_return', 'r1')).toBe('/sale-returns/r1');
    expect(cashRefLink('customer', 'c1')).toBe('/customers?id=c1');
    expect(cashRefLink('shift', 'sh1')).toBe('/shifts?id=sh1');
    expect(cashRefLink('purchase_order', 'o1')).toBe('/purchases/o1');
    expect(cashRefLink('invoice', null)).toBeNull();
    expect(diffView(-10000)).toEqual({ text: '-10.000đ', cls: 'text-red-600' });
    expect(diffView(5000)).toEqual({ text: '+5.000đ', cls: 'text-emerald-600' });
    expect(diffView(0).text).toBe('0đ');
  });
});
