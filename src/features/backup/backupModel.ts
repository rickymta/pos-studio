import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';

export type BackupOverview = components['schemas']['BackupOverviewDto'];
export type Backup = components['schemas']['BackupDto'];
export type BackupKind = components['schemas']['BackupKindDto'];
export type BackupSettings = components['schemas']['BackupSettingsDto'];
export type BackupStatus = components['schemas']['BackupStatusDto'];

/** Khoá query của `GET /backups` (trang Sao lưu và banner dùng chung). */
export const BACKUPS_KEY = ['backups'] as const;

/** Không có bản tự động thành công trong chừng này thì cảnh báo (bản hằng ngày trễ hơn một ngày). */
export const STALE_AFTER_MS = 36 * 3600_000;

/** Số bản tự động giữ lại (khớp `KEEP_RANGE` của máy chính). */
export const KEEP_MIN = 1;
export const KEEP_MAX = 365;

/** Giờ hằng ngày `HH:MM` 00:00–23:59 (đủ hai chữ số, như `parse_daily_at` của máy chính). */
export function validateDailyAt(s: string): boolean {
  return /^([01]\d|2[0-3]):[0-5]\d$/.test(s);
}

/** Cỡ file: `512 B`, `1,5 KB`, `25 MB`, `1,25 GB` (dấu phẩy thập phân, tối đa 2 chữ số lẻ). */
export function formatBytes(n: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  const text = i === 0 ? String(Math.round(v)) : String(Math.round(v * 100) / 100);
  return `${text.replace('.', ',')} ${units[i]}`;
}

export function backupKindLabel(kind: BackupKind | null | undefined): string {
  return kind ? vi.backup.kinds[kind] : '—';
}

function localDate(d: Date): string {
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/**
 * Lúc máy chính sẽ tự sao lưu hằng ngày lần tới (giờ máy, như `daily_due`): hôm nay chưa tới giờ
 * → hôm nay lúc `dailyAt`; quá giờ mà hôm nay chưa có bản → ngay bây giờ (chạy bù); hôm nay đã
 * có → ngày mai. `dailyAt` hỏng → `null`.
 */
export function nextDailyRun(now: Date, dailyAt: string, lastDaily: string | null): Date | null {
  if (!validateDailyAt(dailyAt)) return null;
  const [h, m] = dailyAt.split(':').map(Number) as [number, number];
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate(), h, m);
  const doneToday = lastDaily === localDate(now);
  if (doneToday) return new Date(today.getFullYear(), today.getMonth(), today.getDate() + 1, h, m);
  return now < today ? today : now;
}

export type WarningKind =
  'stale' | 'disabled' | 'error' | 'clockBehind' | 'dirUnavailable' | 'sameDisk';

export interface BackupWarning {
  kind: WarningKind;
  /** `warn` hiện cả ở banner; `info` chỉ ở trang Sao lưu. */
  severity: 'warn' | 'info';
  message: string;
}

const AUTO_KINDS: readonly BackupKind[] = ['daily', 'shift_close'];

function time(iso: string | null | undefined): number | null {
  if (!iso) return null;
  const ms = Date.parse(iso);
  return Number.isNaN(ms) ? null : ms;
}

/**
 * Cảnh báo sao lưu: tắt tự sao lưu; không có bản tự động thành công trong 36 giờ (chưa có bản tự
 * động nào thì chỉ khi máy đã có bản khác cũ hơn 36 giờ — cửa hàng mới chưa tới giờ hằng ngày
 * không bị cảnh báo); lỗi gần nhất; giờ máy lùi so với bản mới nhất; thư mục không dùng được;
 * thư mục cùng ổ với dữ liệu.
 */
export function backupWarnings(o: BackupOverview, now: Date): BackupWarning[] {
  const out: BackupWarning[] = [];
  const w = vi.backup.warnings;
  if (!o.settings.enabled) {
    out.push({ kind: 'disabled', severity: 'warn', message: w.disabled });
  } else {
    const readable = o.items
      .filter((b) => !b.error)
      .map((b) => ({ kind: b.kind, at: time(b.created_at) }))
      .filter((b): b is { kind: BackupKind | null | undefined; at: number } => b.at !== null);
    const autos = readable.filter((b) => b.kind && AUTO_KINDS.includes(b.kind)).map((b) => b.at);
    const reference = autos.length > 0 ? Math.max(...autos) : null;
    const oldestAny = readable.length > 0 ? Math.min(...readable.map((b) => b.at)) : null;
    const stale =
      reference !== null
        ? now.getTime() - reference > STALE_AFTER_MS
        : oldestAny !== null && now.getTime() - oldestAny > STALE_AFTER_MS;
    if (stale) out.push({ kind: 'stale', severity: 'warn', message: w.stale });
  }
  if (o.status.last_error) {
    out.push({
      kind: 'error',
      severity: 'warn',
      message: w.error(o.status.last_error.message),
    });
  }
  if (o.status.clock_behind) {
    out.push({ kind: 'clockBehind', severity: 'warn', message: w.clockBehind });
  }
  if (o.status.dir_warning === 'unavailable') {
    out.push({ kind: 'dirUnavailable', severity: 'warn', message: w.dirUnavailable });
  } else if (o.status.dir_warning === 'same_disk_as_data') {
    out.push({ kind: 'sameDisk', severity: 'info', message: w.sameDisk });
  }
  return out;
}
