// Khoảng ngày của báo cáo (không React): chọn nhanh, số ngày, nhóm hợp lệ (T5: nhóm ngày tối đa
// 186 ngày; > 62 ngày thì gợi ý Tuần). "Hôm nay" theo giờ máy khách.

export type ReportGroup = 'day' | 'week' | 'month';
export type Preset =
  'today' | 'yesterday' | 'last7' | 'thisMonth' | 'lastMonth' | 'thisYear' | 'custom';

export const PRESETS: readonly Preset[] = [
  'today',
  'yesterday',
  'last7',
  'thisMonth',
  'lastMonth',
  'thisYear',
  'custom',
];
export const GROUPS: readonly ReportGroup[] = ['day', 'week', 'month'];

/** Nhóm theo ngày tối đa từng này ngày (khớp máy chính, T5). */
export const MAX_DAY_GROUP_DAYS = 186;
/** Dài hơn từng này ngày thì tự chuyển Ngày → Tuần. */
export const SUGGEST_WEEK_DAYS = 62;

export interface DateRangeValue {
  from: string;
  to: string;
  group?: ReportGroup;
}

/** Ngày giờ máy → `YYYY-MM-DD`. */
export function ymd(d: Date): string {
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  return `${d.getFullYear()}-${mm}-${dd}`;
}

function addDays(d: Date, n: number): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);
}

/** Khoảng của một lựa chọn nhanh (`custom` → `null`). */
export function presetRange(p: Preset, today: Date): { from: string; to: string } | null {
  const y = today.getFullYear();
  const m = today.getMonth();
  switch (p) {
    case 'today':
      return { from: ymd(today), to: ymd(today) };
    case 'yesterday': {
      const d = ymd(addDays(today, -1));
      return { from: d, to: d };
    }
    case 'last7':
      return { from: ymd(addDays(today, -6)), to: ymd(today) };
    case 'thisMonth':
      return { from: ymd(new Date(y, m, 1)), to: ymd(today) };
    case 'lastMonth':
      return { from: ymd(new Date(y, m - 1, 1)), to: ymd(new Date(y, m, 0)) };
    case 'thisYear':
      return { from: ymd(new Date(y, 0, 1)), to: ymd(today) };
    case 'custom':
      return null;
  }
}

/** Lựa chọn nhanh khớp với khoảng (không khớp cái nào → `custom`). */
export function detectPreset(from: string, to: string, today: Date): Preset {
  for (const p of PRESETS) {
    const r = presetRange(p, today);
    if (r && r.from === from && r.to === to) return p;
  }
  return 'custom';
}

function parseYmd(s: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s);
  return m ? Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3])) : null;
}

/** Số ngày trong khoảng, gồm cả hai đầu (khoảng sai → 0). */
export function rangeDays(from: string, to: string): number {
  const a = parseYmd(from);
  const b = parseYmd(to);
  if (a === null || b === null || b < a) return 0;
  return Math.round((b - a) / 86_400_000) + 1;
}

/** Nhóm hợp với độ dài khoảng: tự chuyển Ngày → Tuần khi > 62 ngày (Ngày bị khoá khi > 186). */
export function fitGroup(group: ReportGroup, days: number): ReportGroup {
  if (group === 'day' && days > SUGGEST_WEEK_DAYS) return 'week';
  return group;
}
