import {
  normalizeInvoiceCode,
  refundAmount,
  returnQtyError,
  returnable,
  todayLocal,
} from './returnModel';

describe('returnModel', () => {
  it('refundAmount: trả một phần làm tròn, trả hết phần còn lại thì ra đúng tiền còn lại', () => {
    expect(
      refundAmount(
        { net_total: 50000, qty_milli: 3000, returned_qty_milli: 0, returned_amount: 0 },
        1000,
      ),
    ).toBe(16667);
    expect(
      refundAmount(
        { net_total: 50000, qty_milli: 3000, returned_qty_milli: 2000, returned_amount: 33334 },
        1000,
      ),
    ).toBe(16666);
    expect(
      refundAmount(
        { net_total: 50000, qty_milli: 3000, returned_qty_milli: 0, returned_amount: 0 },
        0,
      ),
    ).toBe(0);
  });

  it('returnable và returnQtyError chặn số vượt đã mua trừ đã trả', () => {
    const line = { qty_milli: 3000, returned_qty_milli: 1000, factor_milli: 24000 };
    expect(returnable(line)).toBe(2000);
    expect(returnQtyError(line, 2000)).toBeUndefined();
    expect(returnQtyError(line, 2001)).toBe('over');
    expect(returnQtyError(line, 0)).toBeUndefined();
    // 0,001 thùng = 0,024 chai: vẫn chia hết; đơn vị 1,5 thì 0,001 ra 0,0015 → lẻ.
    expect(returnQtyError({ ...line, factor_milli: 1500 }, 1)).toBe('notDivisible');
  });

  it('todayLocal và normalizeInvoiceCode', () => {
    expect(todayLocal(new Date(2026, 0, 5, 23, 30))).toBe('2026-01-05');
    expect(normalizeInvoiceCode(' hd000001 ')).toBe('HD000001');
  });
});
