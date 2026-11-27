import { uuid7 } from './uuid7';

const V7 = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

describe('uuid7', () => {
  it('đúng dạng UUID v7 chữ thường có gạch nối', () => {
    for (let i = 0; i < 50; i++) expect(uuid7()).toMatch(V7);
  });

  it('1000 id liên tiếp tăng dần (kể cả trong cùng 1 ms)', () => {
    const ids = Array.from({ length: 1000 }, () => uuid7());
    for (let i = 1; i < ids.length; i++) expect(ids[i]! > ids[i - 1]!).toBe(true);
    expect(new Set(ids).size).toBe(1000);
  });

  it('48 bit đầu là thời điểm tạo (ms)', () => {
    const before = Date.now();
    const id = uuid7();
    const after = Date.now();
    const ms = parseInt(id.slice(0, 8) + id.slice(9, 13), 16);
    // Bộ đếm tràn có thể đẩy mốc thời gian lên vài ms.
    expect(ms).toBeGreaterThanOrEqual(before);
    expect(ms).toBeLessThanOrEqual(after + 5);
  });

  it('đồng hồ lùi vẫn không sinh id nhỏ hơn', () => {
    const a = uuid7(Date.now() + 10_000);
    const b = uuid7(Date.now());
    expect(b > a).toBe(true);
  });
});
