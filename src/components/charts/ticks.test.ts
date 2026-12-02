import { formatVndShort } from '@/lib/format';
import { niceTicks } from './ticks';

describe('niceTicks', () => {
  it('niceTicks: (0, 1.234.000) → 0, 250k…1,25tr; (−9.000, 207.000) gồm 0; (0,0) không NaN', () => {
    const t = niceTicks(0, 1_234_000);
    expect(t).toEqual([0, 250_000, 500_000, 750_000, 1_000_000, 1_250_000]);
    expect(t.map(formatVndShort)).toEqual(['0', '250 N', '500 N', '750 N', '1 tr', '1,25 tr']);

    const neg = niceTicks(-9_000, 207_000);
    expect(neg).toContain(0);
    expect(neg[0]).toBeLessThanOrEqual(-9_000);
    expect(neg.at(-1)).toBeGreaterThanOrEqual(207_000);
    // Bước đều.
    const steps = new Set(neg.slice(1).map((v, i) => v - neg[i]!));
    expect(steps.size).toBe(1);

    for (const z of [niceTicks(0, 0), niceTicks(-5, -5), niceTicks(NaN, 3)]) {
      expect(z.length).toBeGreaterThanOrEqual(2);
      expect(z.every(Number.isFinite)).toBe(true);
      expect(z).toContain(0);
    }
    expect(niceTicks(0, 0.3)).toEqual([0, 0.1, 0.2, 0.3]);
    expect(niceTicks(-300_000, -10_000).at(-1)).toBe(0);
  });
});
