import { COCA } from '@/features/mobile/lookup/lookup.fixtures';
import { vi as t } from '@/locales/vi';
import {
  defaultPurchaseUnit,
  lineDraftValid,
  priceMode,
  purchaseUnits,
} from './mobilePurchaseModel';
import type { LineDraft } from './mobilePurchaseModel';
import { PEPSI } from './purchase.fixtures';

const draft = (over: Partial<LineDraft> = {}): LineDraft => ({
  unitId: 'u-pthung',
  qtyMilli: 1000,
  price: null,
  lotNo: '',
  expiry: '',
  ...over,
});

describe('mobilePurchaseModel', () => {
  it('defaultPurchaseUnit: mã thùng (for_purchase) → thùng; mã chai không for_purchase → đơn vị mặc định nhập', () => {
    expect(defaultPurchaseUnit(PEPSI, 'u-lon')?.name).toBe('lon');
    expect(defaultPurchaseUnit(PEPSI, 'u-pthung')?.name).toBe('thùng');
    // COCA: chai không dùng để nhập → thùng (mặc định nhập).
    expect(defaultPurchaseUnit(COCA, 'u-chai')?.name).toBe('thùng');
    expect(defaultPurchaseUnit(PEPSI)?.name).toBe('thùng');
    expect(purchaseUnits(COCA).map((u) => u.name)).toEqual(['thùng']);
    // Không khai đơn vị nhập nào: mọi đơn vị, đơn vị đầu tiên.
    const none = {
      units: PEPSI.units.map((u) => ({ ...u, for_purchase: false, is_default_purchase: false })),
    };
    expect(defaultPurchaseUnit(none)?.name).toBe('lon');
  });

  it('priceMode: không view_cost → hidden; view_cost → readonly; view_cost + edit_cost → edit', () => {
    expect(priceMode(['purchase.create', 'purchase.edit_cost'])).toBe('hidden');
    expect(priceMode(['purchase.create', 'product.view_cost'])).toBe('readonly');
    expect(priceMode(['product.view_cost', 'purchase.edit_cost'])).toBe('edit');
  });

  it('lineDraftValid: số lượng, chia hết, giá, HSD bắt buộc với hàng theo lô', () => {
    expect(lineDraftValid(draft(), PEPSI)).toBeNull();
    expect(lineDraftValid(draft({ qtyMilli: 0 }), PEPSI)).toBe(
      t.purchasing.form.errors.qtyPositive,
    );
    // 0,0001 thùng = 2,4 phần nghìn lon: lẻ dưới phần nghìn.
    expect(lineDraftValid(draft({ qtyMilli: 1 }), { ...PEPSI })).toBeNull();
    expect(
      lineDraftValid(draft({ unitId: 'u-lon', qtyMilli: 1 }), {
        ...PEPSI,
        units: [{ ...PEPSI.units[0]!, factor_milli: 1500 }],
      }),
    ).toBe(t.purchasing.form.errors.qtyNotDivisible);
    expect(lineDraftValid(draft({ price: -1 }), PEPSI)).toBe(t.mobile.purchase.priceInvalid);
    expect(lineDraftValid(draft({ unitId: 'x' }), PEPSI)).toBe(t.mobile.purchase.pickUnit);
    expect(lineDraftValid(draft({ unitId: 'u-thung' }), COCA)).toBe(t.mobile.purchase.needExpiry);
    expect(lineDraftValid(draft({ unitId: 'u-thung', expiry: '2027-01-31' }), COCA)).toBeNull();
  });
});
