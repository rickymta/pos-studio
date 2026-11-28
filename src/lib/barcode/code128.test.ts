import { code128Modules } from './code128';
import fixtures from './fixtures.json';

const bits = (m: boolean[] | null) => m?.map((b) => (b ? '1' : '0')).join('');

describe('Code128', () => {
  it('code128Modules khớp fixtures (chữ thường, khoảng trắng, ký tự ~)', () => {
    const cases = fixtures.cases.filter((c) => c.kind === 'code128');
    expect(cases.map((c) => c.text)).toEqual(
      expect.arrayContaining(['SP000123', 'hello world', expect.stringContaining('~')]),
    );
    for (const c of cases) {
      const m = code128Modules(c.text);
      expect(m?.length, c.text).toBe(11 * (c.text.length + 3) + 2);
      expect(bits(m), c.text).toBe(c.modules);
    }
  });

  it('rỗng hoặc ký tự ngoài ASCII in được → null', () => {
    expect(code128Modules('')).toBeNull();
    expect(code128Modules('Bánh')).toBeNull();
    expect(code128Modules('a\tb')).toBeNull();
    expect(code128Modules('\x7f')).toBeNull();
  });
});
