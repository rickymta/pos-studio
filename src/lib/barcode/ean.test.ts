import { ean13Modules, ean8Modules, gs1CheckDigit } from './ean';
import fixtures from './fixtures.json';
import { symbolFor } from './symbol';

const bits = (m: boolean[] | null | undefined) => m?.map((b) => (b ? '1' : '0')).join('');
const cases = fixtures.cases;

describe('EAN', () => {
  it('ean13Modules khớp fixtures; sai số kiểm tra / 12 chữ số → null', () => {
    const ean13 = cases.filter((c) => c.kind === 'ean13');
    expect(ean13.length).toBeGreaterThanOrEqual(8);
    for (const c of ean13) expect(bits(ean13Modules(c.text)), c.text).toBe(c.modules);
    for (const c of cases.filter((c) => c.kind === 'ean8'))
      expect(bits(ean8Modules(c.text)), c.text).toBe(c.modules);

    expect(ean13Modules('5901234123458')).toBeNull();
    expect(ean13Modules('590123412345')).toBeNull();
    expect(ean13Modules('59012341234a7')).toBeNull();
    expect(ean8Modules('96385075')).toBeNull();
    expect(ean8Modules('9638507')).toBeNull();
    expect(gs1CheckDigit('290000000001')).toBe(8);
  });

  it('symbolFor: UPC-A → EAN-13 thêm 0; EAN-8; chuỗi có dấu tiếng Việt → null; còn lại Code128', () => {
    for (const c of cases) {
      const s = symbolFor(c.input);
      expect(s?.kind, c.input).toBe(c.kind);
      expect(s?.text, c.input).toBe(c.text);
      expect(bits(s?.modules), c.input).toBe(c.modules);
    }
    expect(symbolFor('036000291452')).toMatchObject({
      kind: 'ean13',
      text: '0036000291452',
      quiet: [11, 7],
    });
    expect(symbolFor('96385074')).toMatchObject({ kind: 'ean8', quiet: [7, 7] });
    expect(symbolFor('SP000123')).toMatchObject({ kind: 'code128', quiet: [10, 10] });
    expect(symbolFor('Bánh mì')).toBeNull();
    expect(symbolFor('')).toBeNull();
  });
});
