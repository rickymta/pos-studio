// Dàn trang tem: độ rộng module theo chấm máy in 203 dpi, chia trang, bố cục trong một tem.
import type { LabelTemplate } from './templates';

/** Một chấm của máy in tem nhiệt 203 dpi, mm. */
export const DOT_MM = 25.4 / 203;
/** Module hẹp nhất: 2 chấm ≈ 0,25 mm (nhỏ hơn thì máy quét khó đọc). */
export const MIN_DOTS = 2;
export const MAX_DOTS = 3;
/** Số tem tối đa một lần in (T19). */
export const MAX_LABELS = 1000;

/** Nội dung in trên tem. */
export interface LabelContent {
  store_name: boolean;
  name: boolean;
  price: boolean;
  unit: boolean;
  sku: boolean;
}

export const DEFAULT_CONTENT: LabelContent = {
  store_name: false,
  name: true,
  price: true,
  unit: true,
  sku: false,
};

/**
 * Độ rộng một module (mm): số chấm nguyên lớn nhất (tối đa 3) sao cho `totalModules` (mã + vùng
 * lặng) vừa `availableMm`, tối thiểu 2 chấm; không vừa → `null` (tem quá hẹp).
 */
export function moduleMm(totalModules: number, availableMm: number): number | null {
  for (let dots = MAX_DOTS; dots >= MIN_DOTS; dots--) {
    const mm = dots * DOT_MM;
    if (totalModules * mm <= availableMm + 1e-9) return mm;
  }
  return null;
}

export class TooManyLabelsError extends Error {
  constructor(readonly total: number) {
    super(`TOO_MANY_LABELS:${total}`);
  }
}

/** Tổng số tem của các dòng. */
export function totalCopies(items: readonly { copies: number }[]): number {
  return items.reduce((s, i) => s + Math.max(0, Math.floor(i.copies)), 0);
}

/**
 * Trải các dòng (`copies` tem mỗi dòng, theo thứ tự) ra từng trang của mẫu, `cols × rows` tem
 * một trang. Quá `MAX_LABELS` tem → `TooManyLabelsError`.
 */
export function paginate<T>(
  items: readonly { item: T; copies: number }[],
  tpl: LabelTemplate,
): T[][] {
  const total = totalCopies(items);
  if (total > MAX_LABELS) throw new TooManyLabelsError(total);
  const perPage = Math.max(1, tpl.cols * tpl.rows);
  const pages: T[][] = [];
  let page: T[] = [];
  for (const { item, copies } of items) {
    for (let i = 0; i < Math.floor(copies); i++) {
      page.push(item);
      if (page.length === perPage) {
        pages.push(page);
        page = [];
      }
    }
  }
  if (page.length > 0) pages.push(page);
  return pages;
}

/** Vị trí góc trên trái của tem thứ `index` trên trang (mm). */
export function labelOrigin(tpl: LabelTemplate, index: number): { x: number; y: number } {
  const col = index % tpl.cols;
  const row = Math.floor(index / tpl.cols);
  return {
    x: tpl.margin_mm.left + col * (tpl.label.width_mm + tpl.gap_mm.x),
    y: tpl.margin_mm.top + row * (tpl.label.height_mm + tpl.gap_mm.y),
  };
}

/** Độ rộng trung bình một ký tự so với cỡ chữ (font sans hẹp). */
const CHAR_EM = 0.55;

/**
 * Ngắt tên thành tối đa `maxLines` dòng vừa `widthMm` với cỡ chữ `fontMm` (ước lượng theo số ký
 * tự, vì tem được dựng trước khi đo được chữ); phần thừa cắt bằng "…".
 */
export function wrapName(name: string, widthMm: number, fontMm: number, maxLines = 2): string[] {
  const perLine = Math.max(4, Math.floor(widthMm / (fontMm * CHAR_EM)));
  const lines: string[] = [];
  let cur = '';
  for (let w of name.trim().split(/\s+/).filter(Boolean)) {
    // Từ dài hơn một dòng: cắt cứng.
    while (w.length > perLine) {
      if (cur) lines.push(cur);
      cur = '';
      lines.push(w.slice(0, perLine));
      w = w.slice(perLine);
    }
    if (!w) continue;
    const next = cur ? `${cur} ${w}` : w;
    if (next.length <= perLine) cur = next;
    else {
      lines.push(cur);
      cur = w;
    }
  }
  if (cur) lines.push(cur);
  if (lines.length <= maxLines) return lines;
  const out = lines.slice(0, maxLines);
  const last = out[maxLines - 1]!;
  out[maxLines - 1] = `${last.slice(0, perLine - 1).trimEnd()}…`;
  return out;
}

/** Bố cục các phần trong một tem (mm, tính từ góc trên trái tem). */
export interface LabelBox {
  pad: number;
  storeFont: number;
  nameFont: number;
  priceFont: number;
  digitsFont: number;
  skuFont: number;
}

/** Cỡ chữ theo chiều cao tem: tem 21–22 mm dùng chữ nhỏ, 30 mm trở lên chữ vừa. */
export function labelBox(heightMm: number): LabelBox {
  const k = Math.min(1.4, Math.max(0.8, heightMm / 22));
  return {
    pad: 1.2,
    storeFont: 1.9 * k,
    nameFont: 2.3 * k,
    priceFont: 3.4 * k,
    digitsFont: 2 * k,
    skuFont: 1.8 * k,
  };
}
