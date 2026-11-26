import {
  defaultUnits,
  describeFactor,
  normalizeBarcode,
  setDefault,
  setFor,
  validateUnits,
} from './unitsModel';
import type { UnitDraft } from './unitsModel';

function extra(over: Partial<UnitDraft>): UnitDraft {
  return {
    key: 'u2',
    name: 'thùng',
    factor_milli: 24000,
    sale_price: 0,
    for_sale: true,
    for_purchase: true,
    is_default_sale: false,
    is_default_purchase: false,
    barcodes: [],
    ...over,
  };
}

describe('unitsModel', () => {
  it('đơn vị mặc định hợp lệ', () => {
    expect(validateUnits(defaultUnits('chai'), 'chai')).toEqual({});
  });

  it('hai mặc định bán → lỗi trên trường is_default_sale', () => {
    const units = [...defaultUnits('chai'), extra({ is_default_sale: true })];
    const errs = validateUnits(units, 'chai');
    expect(errs[`${units[0]!.key}.is_default_sale`]).toBeTruthy();
    expect(errs['u2.is_default_sale']).toBeTruthy();
  });

  it("thiếu đơn vị cơ bản → lỗi chung 'units'", () => {
    const units = [
      extra({
        factor_milli: 24000,
        name: 'thùng',
        is_default_sale: true,
        is_default_purchase: true,
      }),
    ];
    expect(validateUnits(units, 'chai').units).toBeTruthy();
  });

  it('trùng mã vạch giữa hai đơn vị → lỗi barcodes', () => {
    const base = defaultUnits('chai');
    base[0]!.barcodes = ['8935049500469'];
    const units = [...base, extra({ barcodes: ['8935049500469'] })];
    const errs = validateUnits(units, 'chai');
    expect(errs['u2.barcodes']).toBeTruthy();
  });

  it('trùng tên và trùng hệ số', () => {
    const units = [
      ...defaultUnits('chai'),
      extra({ name: 'Chai', factor_milli: 24000 }),
      extra({ key: 'u3', name: 'lốc', factor_milli: 24000 }),
    ];
    const errs = validateUnits(units, 'chai');
    expect(errs['u2.name']).toBeTruthy();
    expect(errs['u3.factor_milli']).toBeTruthy();
  });

  it('hệ số phải > 0; giá trong khoảng cho phép', () => {
    const errs = validateUnits(
      [...defaultUnits('chai'), extra({ factor_milli: 0, sale_price: -1 })],
      'chai',
    );
    expect(errs['u2.factor_milli']).toBeTruthy();
    expect(errs['u2.sale_price']).toBeTruthy();
  });

  it('mặc định phải thuộc đơn vị bán/nhập', () => {
    const units = [...defaultUnits('chai'), extra({ for_sale: false, is_default_sale: true })];
    units[0]!.is_default_sale = false;
    const errs = validateUnits(units, 'chai');
    expect(errs['u2.is_default_sale']).toBeTruthy();
  });

  it('setDefault chỉ giữ một mặc định theo loại', () => {
    const units = setDefault([...defaultUnits('chai'), extra({})], 'u2', 'sale');
    expect(units.filter((u) => u.is_default_sale).map((u) => u.key)).toEqual(['u2']);
    expect(units.filter((u) => u.is_default_purchase)).toHaveLength(1);
    expect(validateUnits(units, 'chai')).toEqual({});
  });

  it('setFor tắt dùng để bán thì chuyển mặc định sang đơn vị bán khác', () => {
    const base = defaultUnits('chai');
    const units = setFor([...base, extra({})], base[0]!.key, 'sale', false);
    expect(units.find((u) => u.factor_milli === 1000)!.for_sale).toBe(false);
    expect(units.find((u) => u.key === 'u2')!.is_default_sale).toBe(true);
  });

  it('describeFactor', () => {
    expect(describeFactor(24000, 'chai')).toBe('= 24 chai');
    expect(describeFactor(500, 'kg')).toBe('= 0,5 kg');
  });
});

describe('mã vạch giống backend', () => {
  it('chuẩn hoá: cắt khoảng trắng, đúng 12 chữ số thêm số 0', () => {
    expect(normalizeBarcode(' 012345678905 ')).toBe('0012345678905');
    expect(normalizeBarcode('0012345678905')).toBe('0012345678905');
    expect(normalizeBarcode('12345678')).toBe('12345678');
  });

  it('012345678905 và 0012345678905 ở hai đơn vị → trùng', () => {
    const base = defaultUnits('chai');
    base[0]!.barcodes = ['012345678905'];
    const units = [...base, extra({ barcodes: ['0012345678905'] })];
    expect(validateUnits(units, 'chai')['u2.barcodes']).toBeTruthy();
  });

  it('ký tự điều khiển hoặc dài quá 48 → lỗi', () => {
    const base = defaultUnits('chai');
    base[0]!.barcodes = ['12345\u0007678'];
    expect(validateUnits(base, 'chai')[`${base[0]!.key}.barcodes`]).toBeTruthy();
    const long = defaultUnits('chai');
    long[0]!.barcodes = ['1'.repeat(49)];
    expect(validateUnits(long, 'chai')[`${long[0]!.key}.barcodes`]).toBeTruthy();
  });
});
