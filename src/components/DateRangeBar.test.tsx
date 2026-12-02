import { fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { vi as t } from '@/locales/vi';
import { DateRangeBar } from './DateRangeBar';
import { detectPreset, fitGroup, presetRange, rangeDays } from './dateRange';
import type { DateRangeValue } from './dateRange';

const d = t.dateRange;
const TODAY = new Date(2027, 0, 5); // 05/01/2027

function Harness({
  initial,
  onChange,
}: {
  initial: DateRangeValue;
  onChange?: (v: DateRangeValue) => void;
}) {
  const [v, setV] = useState(initial);
  return (
    <DateRangeBar
      value={v}
      today={TODAY}
      onChange={(next) => {
        setV(next);
        onChange?.(next);
      }}
    />
  );
}

describe('DateRangeBar', () => {
  it('khoảng của lựa chọn nhanh, số ngày, gợi ý nhóm', () => {
    expect(presetRange('lastMonth', TODAY)).toEqual({ from: '2026-12-01', to: '2026-12-31' });
    expect(presetRange('thisMonth', TODAY)).toEqual({ from: '2027-01-01', to: '2027-01-05' });
    expect(presetRange('yesterday', TODAY)).toEqual({ from: '2027-01-04', to: '2027-01-04' });
    expect(presetRange('last7', TODAY)).toEqual({ from: '2026-12-30', to: '2027-01-05' });
    expect(presetRange('thisYear', TODAY)).toEqual({ from: '2027-01-01', to: '2027-01-05' });
    expect(presetRange('custom', TODAY)).toBeNull();
    expect(detectPreset('2026-12-01', '2026-12-31', TODAY)).toBe('lastMonth');
    expect(detectPreset('2026-12-02', '2026-12-31', TODAY)).toBe('custom');
    expect(rangeDays('2026-12-01', '2026-12-31')).toBe(31);
    expect(rangeDays('2027-01-05', '2026-12-31')).toBe(0);
    expect(fitGroup('day', 62)).toBe('day');
    expect(fitGroup('day', 63)).toBe('week');
    expect(fitGroup('month', 400)).toBe('month');
  });

  it('Tháng trước ngày 05/01/2027 → 01/12/2026–31/12/2026; > 186 ngày khoá Ngày', () => {
    const changes: DateRangeValue[] = [];
    render(
      <Harness
        initial={{ from: '2027-01-05', to: '2027-01-05', group: 'day' }}
        onChange={(v) => changes.push(v)}
      />,
    );
    fireEvent.change(screen.getByRole('combobox', { name: d.range }), {
      target: { value: 'lastMonth' },
    });
    expect(changes.at(-1)).toEqual({ from: '2026-12-01', to: '2026-12-31', group: 'day' });
    expect((screen.getByLabelText(d.from) as HTMLInputElement).value).toBe('2026-12-01');
    expect((screen.getByLabelText(d.to) as HTMLInputElement).value).toBe('2026-12-31');
    const dayBtn = () => screen.getByRole('button', { name: d.groups.day });
    expect((dayBtn() as HTMLButtonElement).disabled).toBe(false);

    // 01/03/2026 → 31/12/2026: 306 ngày — Ngày bị khoá, tự chuyển sang Tuần.
    fireEvent.change(screen.getByLabelText(d.from), { target: { value: '2026-03-01' } });
    expect(changes.at(-1)).toEqual({ from: '2026-03-01', to: '2026-12-31', group: 'week' });
    expect((dayBtn() as HTMLButtonElement).disabled).toBe(true);
    expect(dayBtn().title).toBe(d.dayLocked(186));
    expect(screen.getByRole('button', { name: d.groups.week }).getAttribute('aria-pressed')).toBe(
      'true',
    );
    expect((screen.getByRole('combobox', { name: d.range }) as HTMLSelectElement).value).toBe(
      'custom',
    );

    // Chọn Tháng.
    fireEvent.click(screen.getByRole('button', { name: d.groups.month }));
    expect(changes.at(-1)?.group).toBe('month');

    // Từ ngày sau đến ngày: đến ngày theo cùng.
    fireEvent.change(screen.getByLabelText(d.from), { target: { value: '2027-02-01' } });
    expect(changes.at(-1)).toMatchObject({ from: '2027-02-01', to: '2027-02-01' });
  });

  it('không có group thì không có nút nhóm', () => {
    render(<Harness initial={{ from: '2027-01-05', to: '2027-01-05' }} />);
    expect(screen.queryByRole('group', { name: d.group })).toBeNull();
  });
});
