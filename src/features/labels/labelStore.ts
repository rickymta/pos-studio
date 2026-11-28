// Lựa chọn in tem lưu theo thiết bị (máy in tem gắn với máy), `localStorage` `pos.labels.v1`
// (T18). Hỏng / thiếu thì dùng mặc định.
import { DEFAULT_CONTENT } from './labelLayout';
import type { LabelContent } from './labelLayout';
import { DEFAULT_CUSTOM, TEMPLATES } from './templates';
import type { CustomTemplate } from './templates';

export const LABEL_PREFS_KEY = 'pos.labels.v1';

export interface LabelPrefs {
  template_id: string;
  custom: CustomTemplate;
  content: LabelContent;
}

export const DEFAULT_PREFS: LabelPrefs = {
  template_id: TEMPLATES[0]!.id,
  custom: DEFAULT_CUSTOM,
  content: DEFAULT_CONTENT,
};

function pickNumbers<T extends object>(base: T, raw: unknown): T {
  const out = { ...base };
  if (raw && typeof raw === 'object') {
    for (const k of Object.keys(base) as (keyof T)[]) {
      const v = (raw as Record<string, unknown>)[k as string];
      if (typeof v === typeof base[k]) out[k] = v as T[keyof T];
    }
  }
  return out;
}

export function loadLabelPrefs(): LabelPrefs {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(LABEL_PREFS_KEY) ?? 'null');
    if (!raw || typeof raw !== 'object') return DEFAULT_PREFS;
    const r = raw as Record<string, unknown>;
    return {
      template_id: typeof r.template_id === 'string' ? r.template_id : DEFAULT_PREFS.template_id,
      custom: pickNumbers(DEFAULT_CUSTOM, r.custom),
      content: pickNumbers(DEFAULT_CONTENT, r.content),
    };
  } catch {
    return DEFAULT_PREFS;
  }
}

export function saveLabelPrefs(p: LabelPrefs): void {
  try {
    localStorage.setItem(LABEL_PREFS_KEY, JSON.stringify(p));
  } catch {
    // Bộ nhớ đầy / bị chặn: chỉ mất lựa chọn đã nhớ.
  }
}
