import { baseQtyMilli, lineTotal, missingExpiry, orderTotals, roundDiv } from './purchaseModel';

describe('purchaseModel', () => {
  it('baseQtyMilli: chia hết mới hợp lệ (khớp base_qty ở backend)', () => {
    expect(baseQtyMilli(1500, 24000)).toBe(36000);
    // Backend chỉ đòi quy ra số nguyên phần nghìn: 0,35 lốc (6000) = 2,1 chai vẫn hợp lệ.
    expect(baseQtyMilli(350, 6000)).toBe(2100);
    // 1,001 gói (2500) = 2,5025 viên → lẻ dưới phần nghìn.
    expect(baseQtyMilli(1001, 2500)).toBeNull();
    expect(baseQtyMilli(1000, 1000)).toBe(1000);
    expect(baseQtyMilli(0, 24000)).toBe(0);
  });

  it('lineTotal làm tròn nửa ra xa số 0 như backend', () => {
    expect(lineTotal(3000, 33333, 0)).toBe(99999);
    expect(lineTotal(1500, 1, 0)).toBe(2); // 1,5 → 2
    expect(lineTotal(500, 1, 0)).toBe(1); // 0,5 → 1
    expect(lineTotal(499, 1, 0)).toBe(0);
    expect(lineTotal(2000, 100000, 5000)).toBe(195000);
    expect(roundDiv(-1500, 1000)).toBe(-2);
    expect(roundDiv(-1499, 1000)).toBe(-1);
  });

  it('lineTotal không mất chính xác với số lớn', () => {
    // Tích qty × giá ≈ 1,23e16 vượt 2^53; kết quả vẫn trong vùng số nguyên an toàn.
    expect(lineTotal(999_999_999, 12_345_679, 0)).toBe(12_345_678_987_654);
    expect(lineTotal(999_999_500, 12_345_679, 0)).toBe(12_345_672_827_161); // đúng ,5 → lên
  });

  it('orderTotals', () => {
    expect(orderTotals([{ line_total: 100000 }, { line_total: 200000 }], 30000, 50000)).toEqual({
      subtotal: 300000,
      total: 270000,
      debt: 220000,
    });
    expect(orderTotals([], 0, 0)).toEqual({ subtotal: 0, total: 0, debt: 0 });
  });

  it('missingExpiry chỉ áp dụng hàng theo lô', () => {
    expect(missingExpiry({ track_lot: true, expiry_date: null })).toBe(true);
    expect(missingExpiry({ track_lot: true, expiry_date: '' })).toBe(true);
    expect(missingExpiry({ track_lot: true, expiry_date: '2027-01-01' })).toBe(false);
    expect(missingExpiry({ track_lot: false, expiry_date: null })).toBe(false);
  });
});
