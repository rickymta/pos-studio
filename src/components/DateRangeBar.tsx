// Chọn khoảng ngày cho báo cáo: chọn nhanh (Hôm nay … Năm nay) hoặc hai ô ngày, kèm nhóm Ngày /
// Tuần / Tháng (T5: nhóm ngày tối đa 186 ngày; > 62 ngày thì tự gợi ý Tuần). "Hôm nay" theo giờ
// máy khách (máy chính và quầy cùng cửa hàng, cùng múi giờ).
import { inlineInputCls } from '@/components/styles';
import { vi } from '@/locales/vi';
import {
  detectPreset,
  fitGroup,
  GROUPS,
  MAX_DAY_GROUP_DAYS,
  PRESETS,
  presetRange,
  rangeDays,
} from './dateRange';
import type { DateRangeValue, Preset } from './dateRange';

const t = vi.dateRange;

export function DateRangeBar({
  value,
  onChange,
  today = new Date(),
}: {
  value: DateRangeValue;
  onChange: (v: DateRangeValue) => void;
  /** Để test; mặc định là hôm nay theo giờ máy. */
  today?: Date;
}) {
  const { from, to, group } = value;
  const preset = detectPreset(from, to, today);
  const days = rangeDays(from, to);
  const dayLocked = days > MAX_DAY_GROUP_DAYS;

  function setRange(nf: string, nt: string) {
    const next: DateRangeValue = { from: nf, to: nt };
    if (group) next.group = fitGroup(group, rangeDays(nf, nt));
    onChange(next);
  }

  return (
    <div className="flex flex-wrap items-center gap-2">
      <select
        aria-label={t.range}
        value={preset}
        onChange={(e) => {
          const r = presetRange(e.target.value as Preset, today);
          if (r) setRange(r.from, r.to);
        }}
        className={`${inlineInputCls} w-40`}
      >
        {PRESETS.map((p) => (
          <option key={p} value={p} disabled={p === 'custom'}>
            {t.presets[p]}
          </option>
        ))}
      </select>
      <input
        type="date"
        aria-label={t.from}
        value={from}
        onChange={(e) => {
          const v = e.target.value;
          if (v) setRange(v, v > to ? v : to);
        }}
        className={`${inlineInputCls} w-40`}
      />
      <span className="text-slate-400">–</span>
      <input
        type="date"
        aria-label={t.to}
        value={to}
        onChange={(e) => {
          const v = e.target.value;
          if (v) setRange(v < from ? v : from, v);
        }}
        className={`${inlineInputCls} w-40`}
      />
      {days > 1 && <span className="text-slate-500">{t.days(days)}</span>}
      {group && (
        <div role="group" aria-label={t.group} className="ml-2 flex items-center gap-1">
          <span className="text-slate-600">{t.group}</span>
          <div className="flex overflow-hidden rounded border border-slate-300">
            {GROUPS.map((g) => {
              const disabled = g === 'day' && dayLocked;
              return (
                <button
                  key={g}
                  type="button"
                  aria-pressed={group === g}
                  disabled={disabled}
                  title={disabled ? t.dayLocked(MAX_DAY_GROUP_DAYS) : undefined}
                  onClick={() => onChange({ from, to, group: g })}
                  className={`px-3 py-1.5 disabled:cursor-not-allowed disabled:text-slate-300 ${
                    group === g ? 'bg-blue-600 text-white' : 'bg-white hover:bg-slate-50'
                  }`}
                >
                  {t.groups[g]}
                </button>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
