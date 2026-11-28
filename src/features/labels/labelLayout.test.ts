import { symbolFor, totalModules } from '@/lib/barcode/symbol';
import {
  DOT_MM,
  MAX_LABELS,
  TooManyLabelsError,
  labelOrigin,
  moduleMm,
  paginate,
  wrapName,
} from './labelLayout';
import { customTemplate, DEFAULT_CUSTOM, pageCss, templateById, TEMPLATES } from './templates';

const ean13 = totalModules(symbolFor('2900000000018')!); // 95 + vùng lặng 11 + 7

describe('labelLayout', () => {
  it('moduleMm: số chấm nguyên 2–3 cho cả mã + vùng lặng; 40 / 35 mm chọn 2 chấm, 43 mm chọn 3, 20 mm → null', () => {
    expect(ean13).toBe(113);
    expect(DOT_MM).toBeCloseTo(0.12512, 5);
    // 3 chấm: 113 × 0,375 mm = 42,4 mm.
    expect(moduleMm(ean13, 43)).toBeCloseTo(3 * DOT_MM);
    expect(moduleMm(ean13, 40)).toBeCloseTo(2 * DOT_MM);
    expect(moduleMm(ean13, 35)).toBeCloseTo(2 * DOT_MM);
    expect(moduleMm(ean13, 20)).toBeNull();
    // Không vùng lặng thì 40 mm đủ 3 chấm (95 × 0,375 = 35,7 mm).
    expect(moduleMm(95, 40)).toBeCloseTo(3 * DOT_MM);
    // Code128 "SP000123" (123 module + 20 vùng lặng) không vừa tem 35 mm.
    expect(moduleMm(totalModules(symbolFor('SP000123')!), 34)).toBeNull();
  });

  it('paginate: roll-2x35x22 5 tem → 3 trang (2,2,1); a4-65 70 tem → 2 trang; > 1000 tem → lỗi', () => {
    const roll = templateById('roll-2x35x22', DEFAULT_CUSTOM);
    const pages = paginate(
      [
        { item: 'A', copies: 3 },
        { item: 'B', copies: 2 },
      ],
      roll,
    );
    expect(pages).toEqual([['A', 'A'], ['A', 'B'], ['B']]);

    const a4 = TEMPLATES.find((t) => t.id === 'a4-65')!;
    const sheets = paginate([{ item: 'X', copies: 70 }], a4);
    expect(sheets.map((p) => p.length)).toEqual([65, 5]);

    expect(() => paginate([{ item: 'X', copies: MAX_LABELS + 1 }], a4)).toThrow(TooManyLabelsError);
    expect(paginate([{ item: 'X', copies: MAX_LABELS }], a4)).toHaveLength(16);
  });

  it('mẫu: khổ trang khớp số tem, khe, lề; @page đúng mm; tuỳ chỉnh kẹp 1–5 cột', () => {
    for (const t of TEMPLATES) {
      const right = labelOrigin(t, t.cols - 1).x + t.label.width_mm;
      const bottom = labelOrigin(t, t.cols * t.rows - 1).y + t.label.height_mm;
      expect(right, t.id).toBeLessThanOrEqual(t.page.width_mm + 1e-9);
      expect(bottom, t.id).toBeLessThanOrEqual(t.page.height_mm + 1e-9);
    }
    expect(pageCss(TEMPLATES[1]!)).toBe('@page { size: 74mm 22mm; margin: 0; }');
    const c = customTemplate({ cols: 9, width_mm: 30, height_mm: 20, gap_mm: 2, margin_mm: 1 });
    expect(c).toMatchObject({ cols: 5, rows: 1, page: { width_mm: 160, height_mm: 20 } });
  });

  it('wrapName: tối đa 2 dòng, thừa thì cắt bằng …', () => {
    expect(wrapName('Nước suối', 30, 2.3)).toEqual(['Nước suối']);
    const long = wrapName(
      'Sữa tươi tiệt trùng có đường Vinamilk hộp 180 ml thùng 48 hộp loại đặc biệt',
      32,
      2.3,
    );
    expect(long).toHaveLength(2);
    expect(long[1]!.endsWith('…')).toBe(true);
    expect(wrapName('A'.repeat(80), 20, 2.3).every((l) => l.length <= 16)).toBe(true);
  });
});
