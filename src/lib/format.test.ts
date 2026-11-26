import { formatDate, formatQty, formatVnd, parseVnd } from './format';

describe('format', () => {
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
});
