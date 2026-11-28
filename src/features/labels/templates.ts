// Mẫu khổ tem dựng sẵn (T18). Đơn vị mm. Mẫu cuộn: mỗi trang in là một hàng tem
// (`@page` = khổ cuộn × cao tem); A4: một tờ decal.
import { vi } from '@/locales/vi';

export interface LabelTemplate {
  id: string;
  name: string;
  page: { width_mm: number; height_mm: number };
  cols: number;
  rows: number;
  label: { width_mm: number; height_mm: number };
  gap_mm: { x: number; y: number };
  margin_mm: { top: number; left: number };
}

/** Thông số mẫu tuỳ chỉnh (cuộn, một hàng tem mỗi trang). */
export interface CustomTemplate {
  cols: number;
  width_mm: number;
  height_mm: number;
  gap_mm: number;
  margin_mm: number;
}

export const CUSTOM_ID = 'custom';

const tname = (id: string): string => vi.labels.templates[id] ?? id;

export const DEFAULT_CUSTOM: CustomTemplate = {
  cols: 1,
  width_mm: 50,
  height_mm: 30,
  gap_mm: 2,
  margin_mm: 0,
};

export const TEMPLATES: readonly LabelTemplate[] = [
  {
    id: 'roll-40x30',
    name: tname('roll-40x30'),
    page: { width_mm: 40, height_mm: 30 },
    cols: 1,
    rows: 1,
    label: { width_mm: 40, height_mm: 30 },
    gap_mm: { x: 0, y: 0 },
    margin_mm: { top: 0, left: 0 },
  },
  {
    id: 'roll-2x35x22',
    name: tname('roll-2x35x22'),
    page: { width_mm: 74, height_mm: 22 },
    cols: 2,
    rows: 1,
    label: { width_mm: 35, height_mm: 22 },
    gap_mm: { x: 2, y: 0 },
    margin_mm: { top: 0, left: 1 },
  },
  {
    id: 'roll-3x35x22',
    name: tname('roll-3x35x22'),
    page: { width_mm: 110, height_mm: 22 },
    cols: 3,
    rows: 1,
    label: { width_mm: 35, height_mm: 22 },
    gap_mm: { x: 2, y: 0 },
    margin_mm: { top: 0, left: 0.5 },
  },
  {
    id: 'a4-65',
    name: tname('a4-65'),
    page: { width_mm: 210, height_mm: 297 },
    cols: 5,
    rows: 13,
    label: { width_mm: 38.1, height_mm: 21.2 },
    gap_mm: { x: 2.5, y: 0 },
    margin_mm: { top: 10.7, left: 4.75 },
  },
];

const clamp = (n: number, lo: number, hi: number) =>
  Number.isFinite(n) ? Math.min(hi, Math.max(lo, n)) : lo;

/** Mẫu tuỳ chỉnh: cuộn `cols` tem (1–5) mỗi hàng, khổ = lề × 2 + tem + khe. */
export function customTemplate(c: CustomTemplate): LabelTemplate {
  const cols = Math.round(clamp(c.cols, 1, 5));
  const w = clamp(c.width_mm, 10, 200);
  const h = clamp(c.height_mm, 10, 200);
  const gap = clamp(c.gap_mm, 0, 20);
  const margin = clamp(c.margin_mm, 0, 20);
  return {
    id: CUSTOM_ID,
    name: tname(CUSTOM_ID),
    page: { width_mm: round2(margin * 2 + cols * w + (cols - 1) * gap), height_mm: h },
    cols,
    rows: 1,
    label: { width_mm: w, height_mm: h },
    gap_mm: { x: gap, y: 0 },
    margin_mm: { top: 0, left: margin },
  };
}

function round2(n: number): number {
  return Math.round(n * 100) / 100;
}

export function templateById(id: string, custom: CustomTemplate): LabelTemplate {
  if (id === CUSTOM_ID) return customTemplate(custom);
  return TEMPLATES.find((t) => t.id === id) ?? TEMPLATES[0]!;
}

/** CSS `@page` cho mẫu: khổ trang đúng mm, không lề (lề nằm trong mẫu). */
export function pageCss(tpl: LabelTemplate): string {
  return `@page { size: ${tpl.page.width_mm}mm ${tpl.page.height_mm}mm; margin: 0; }`;
}
