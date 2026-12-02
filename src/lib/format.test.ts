import {
  formatVndShort,
  formatDate,
  formatDateTime,
  formatQty,
  formatStockQty,
  formatVnd,
  milliToText,
  parseVnd,
} from './format';

describe('format', () => {
  it('milliToText', () => {
    expect(milliToText(1500)).toBe('1,5');
    expect(milliToText(2000)).toBe('2');
    expect(milliToText(-1500)).toBe('-1,5');
    expect(milliToText(-250)).toBe('-0,25');
  });

  it('formatVndShort: tr / tỷ / N, dấu phẩy thập phân', () => {
    expect(formatVndShort(1_250_000)).toBe('1,25 tr');
    expect(formatVndShort(3_400_000_000)).toBe('3,4 tỷ');
    expect(formatVndShort(850_000)).toBe('850 N');
    expect(formatVndShort(250_000)).toBe('250 N');
    expect(formatVndShort(-50_000)).toBe('-50 N');
    expect(formatVndShort(1_234_567_890_000)).toBe('1.234,57 tỷ');
    expect(formatVndShort(0)).toBe('0');
    expect(formatVndShort(500)).toBe('500');
    // Làm tròn sang đơn vị lớn hơn.
    expect(formatVndShort(999_999)).toBe('1 tr');
    expect(formatVndShort(-999_999)).toBe('-1 tr');
    expect(formatVndShort(999_996_000)).toBe('1 tỷ');
    expect(formatVndShort(999.999)).toBe('1 N');
    expect(formatVndShort(994_000)).toBe('994 N');
    expect(formatVndShort(-0.001)).toBe('0');
  });

  it('formatVnd', () => {
    expect(formatVnd(1234000)).toBe('1.234.000đ');
    expect(formatVnd(0)).toBe('0đ');
  });

  it('formatQty bỏ số 0 thừa, dấu phẩy thập phân', () => {
    expect(formatQty(1234, 'kg')).toBe('1,234 kg');
    expect(formatQty(5000, 'chai')).toBe('5 chai');
    expect(formatQty(350, 'kg')).toBe('0,35 kg');
    expect(formatQty(-1500, 'kg')).toBe('-1,5 kg');
    expect(formatQty(1234567, 'kg')).toBe('1.234,567 kg');
  });

  it('parseVnd', () => {
    expect(parseVnd('1.234.000')).toBe(1234000);
    expect(parseVnd('1234000')).toBe(1234000);
    expect(parseVnd('1,234,000')).toBe(1234000);
    expect(parseVnd('abc')).toBeNull();
    expect(parseVnd('')).toBeNull();
  });

  it('formatDate', () => {
    expect(formatDate('2026-11-26T08:15:30.123Z')).toMatch(/^26\/11\/2026$/);
  });

  it('formatDateTime theo giờ máy', () => {
    const d = new Date(2026, 10, 26, 8, 5);
    expect(formatDateTime(d.toISOString())).toBe('26/11/2026 08:05');
    expect(formatDateTime('x')).toBe('');
  });

  it('formatStockQty theo đơn vị lớn kèm lẻ', () => {
    const crate = [
      { name: 'thùng', factor_milli: 24000 },
      { name: 'chai', factor_milli: 1000 },
    ];
    expect(formatStockQty(234000, crate)).toBe('9 thùng 18 chai');
    expect(formatStockQty(240000, crate)).toBe('10 thùng');
    expect(formatStockQty(18500, crate)).toBe('18,5 chai');
    expect(formatStockQty(0, crate)).toBe('0 chai');
    expect(formatStockQty(-5000, [{ name: 'chai', factor_milli: 1000 }])).toBe('-5 chai');
    expect(formatStockQty(-30000, crate)).toBe('-1 thùng 6 chai');
    expect(formatStockQty(350, [{ name: 'kg', factor_milli: 1000 }])).toBe('0,35 kg');
    // Thứ tự truyền vào không quan trọng; đơn vị trùng hệ số chỉ dùng một.
    expect(
      formatStockQty(30000, [
        { name: 'lon', factor_milli: 1000 },
        { name: 'lốc', factor_milli: 6000 },
        { name: 'thùng', factor_milli: 24000 },
      ]),
    ).toBe('1 thùng 1 lốc');
    expect(formatStockQty(1234000, [])).toBe('1.234');
  });
});
