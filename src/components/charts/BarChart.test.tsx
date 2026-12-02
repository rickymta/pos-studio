import { render, screen } from '@testing-library/react';
import { formatVnd, formatVndShort } from '@/lib/format';
import { BarChart } from './BarChart';
import { HBarChart } from './HBarChart';

describe('BarChart', () => {
  it('BarChart: 3 kỳ → 3 rect, cột âm nằm dưới trục, title có số định dạng; 60 kỳ → nhãn thưa', () => {
    const { container, unmount } = render(
      <BarChart
        ariaLabel="Doanh thu"
        format={formatVndShort}
        valueName="Thuần"
        data={[
          { label: '03/11', value: 207_000, value2: 26_000 },
          { label: '04/11', value: -9_000, value2: -2_000 },
          { label: '05/11', value: 0 },
        ]}
      />,
    );
    const bars = container.querySelectorAll('rect');
    expect(bars).toHaveLength(3);
    const zero = [...container.querySelectorAll('[data-axis="y"] text')].find(
      (t) => t.textContent === '0',
    )!;
    const zeroY = Number(zero.getAttribute('y'));
    const [pos, neg] = [bars[0]!, bars[1]!];
    // Cột dương kết thúc ở trục 0, cột âm bắt đầu ở trục 0 và đi xuống.
    expect(Number(pos.getAttribute('y')) + Number(pos.getAttribute('height'))).toBeCloseTo(
      zeroY,
      0,
    );
    expect(Number(neg.getAttribute('y'))).toBeCloseTo(zeroY, 0);
    expect(neg.getAttribute('class')).toContain('fill-red');
    expect(pos.querySelector('title')?.textContent).toBe('03/11 — Thuần: 207 N · 26 N');
    expect(container.querySelectorAll('circle')).toHaveLength(2);
    expect(screen.getByRole('img', { name: 'Doanh thu' })).toBeTruthy();
    unmount();

    const many = Array.from({ length: 60 }, (_, i) => ({ label: `k${i}`, value: i * 1000 }));
    const view = render(<BarChart ariaLabel="60 kỳ" format={formatVnd} data={many} />);
    expect(view.container.querySelectorAll('rect')).toHaveLength(60);
    const xLabels = view.container.querySelectorAll('[data-axis="x"] text');
    expect(xLabels.length).toBeLessThanOrEqual(16);
    expect(xLabels.length).toBeGreaterThan(5);
    // Kỳ cuối luôn có nhãn.
    expect([...xLabels].at(-1)?.textContent).toBe('k59');
    expect(view.container.querySelector('circle')).toBeNull();
  });

  it('toàn số 0 không vẽ NaN', () => {
    const { container } = render(
      <BarChart ariaLabel="0" format={formatVnd} data={[{ label: 'a', value: 0 }]} />,
    );
    expect(container.innerHTML).not.toContain('NaN');
  });
});

describe('HBarChart', () => {
  it('mỗi dòng một thanh, dài theo giá trị, tên dài bị cắt', () => {
    const { container } = render(
      <HBarChart
        ariaLabel="Top"
        format={formatVnd}
        data={[
          { label: 'Coca lon', value: 200_000 },
          { label: 'Một cái tên hàng hoá rất rất dài vượt quá ba mươi ký tự', value: 100_000 },
        ]}
      />,
    );
    const bars = container.querySelectorAll('rect');
    expect(bars).toHaveLength(2);
    expect(Number(bars[0]!.getAttribute('width'))).toBeCloseTo(
      2 * Number(bars[1]!.getAttribute('width')),
      0,
    );
    expect(container.textContent).toContain('…');
    expect(bars[1]!.querySelector('title')?.textContent).toContain('ba mươi ký tự: 100.000đ');
  });
});
