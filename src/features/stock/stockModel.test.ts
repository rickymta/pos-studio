import { docLink } from './stockModel';

describe('docLink', () => {
  it('trỏ tới chứng từ gốc theo ref_type', () => {
    expect(docLink('purchase_order', 'o1')).toBe('/purchases/o1');
    expect(docLink('stocktake', 'k1')).toBe('/stocktakes/k1');
    // Phiếu trả và huỷ phiếu trả đều tham chiếu id phiếu trả.
    expect(docLink('purchase_return', 'r1')).toBe('/purchase-returns/r1');
    expect(docLink('invoice', 'i1')).toBe('/invoices/i1');
    expect(docLink('sale_return', 's1')).toBe('/sale-returns/s1');
  });

  it('không có id hoặc loại chưa có trang thì không có link', () => {
    expect(docLink('purchase_return', null)).toBeNull();
    expect(docLink('opening', 'x')).toBeNull();
    expect(docLink(null, 'x')).toBeNull();
  });
});
