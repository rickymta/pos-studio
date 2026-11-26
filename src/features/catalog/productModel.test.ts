import { emptyDraft, toRequest } from './productModel';

function draftWithCosts() {
  const d = emptyDraft();
  d.units[0]!.last_purchase_price = 8000;
  d.units.push({
    key: 'k-extra',
    name: 'thùng',
    factor_milli: 24000,
    sale_price: 0,
    last_purchase_price: 190000,
    for_sale: true,
    for_purchase: true,
    is_default_sale: false,
    is_default_purchase: false,
    barcodes: [],
  });
  return d;
}

describe('toRequest (R22)', () => {
  it('thiếu product.view_cost: bỏ hẳn khoá last_purchase_price ở mọi đơn vị', () => {
    const req = toRequest(draftWithCosts(), false);
    expect(req.units).toHaveLength(2);
    for (const u of req.units) expect('last_purchase_price' in u).toBe(false);
  });

  it('có product.view_cost: gửi last_purchase_price', () => {
    const req = toRequest(draftWithCosts(), true);
    expect(req.units.map((u) => u.last_purchase_price)).toEqual([8000, 190000]);
  });

  it('có view_cost nhưng đơn vị chưa có giá nhập: không gửi khoá', () => {
    const d = emptyDraft();
    expect('last_purchase_price' in toRequest(d, true).units[0]!).toBe(false);
  });
});
