import type { components } from '@/lib/api/schema';
import { formatDate, formatDateTime } from '@/lib/format';
import { vi } from '@/locales/vi';

export type Device = components['schemas']['DeviceDto'];
export type PairingCode = components['schemas']['PairingCodeDto'];

const t = vi.devices;

export type DeviceStatusKind = 'online' | 'offline' | 'revoked';

/** Dòng "Trạng thái": thu hồi > đang kết nối (có WS mở) > lần cuối thấy. */
export function deviceStatus(d: Device, now: number): { kind: DeviceStatusKind; label: string } {
  if (d.revoked_at) return { kind: 'revoked', label: t.revokedAt(formatDate(d.revoked_at)) };
  if (d.online) return { kind: 'online', label: t.online };
  if (!d.last_seen_at) return { kind: 'offline', label: t.never };
  const ago = Math.max(0, now - Date.parse(d.last_seen_at));
  const mins = Math.floor(ago / 60_000);
  const when =
    mins < 1
      ? t.justNow
      : mins < 60
        ? t.minutesAgo(mins)
        : mins < 24 * 60
          ? t.hoursAgo(Math.floor(mins / 60))
          : formatDateTime(d.last_seen_at);
  return { kind: 'offline', label: t.lastSeen(when) };
}

/** Thời gian còn lại của mã ghép nối: số giây (≥ 0) và chuỗi `mm:ss`. */
export function countdown(expiresAt: string, now: number): { secs: number; text: string } {
  const secs = Math.max(0, Math.ceil((Date.parse(expiresAt) - now) / 1000));
  const mm = String(Math.floor(secs / 60)).padStart(2, '0');
  const ss = String(secs % 60).padStart(2, '0');
  return { secs, text: `${mm}:${ss}` };
}

/** Dấu "đã ghép nối" của từng thiết bị, để nhận ra thiết bị mới / vừa ghép lại. */
export function pairedMarks(devices: readonly Device[]): Map<string, string> {
  return new Map(devices.map((d) => [d.id, d.paired_at]));
}

/**
 * Thiết bị vừa ghép nối kể từ lúc chụp `before`: id mới, hoặc id cũ có `paired_at` đổi (ghép lại,
 * N2). So với ảnh chụp chứ không so giờ, để không lệch theo đồng hồ của máy chính.
 */
export function newlyPaired(
  before: ReadonlyMap<string, string>,
  devices: readonly Device[],
): Device | undefined {
  return devices.find((d) => !d.revoked_at && before.get(d.id) !== d.paired_at);
}

/** Thu hồi được: không phải máy chính, không phải thiết bị đang dùng, chưa thu hồi (N4). */
export function canRevoke(d: Device): boolean {
  return d.kind !== 'main' && !d.is_current && !d.revoked_at;
}

/** Ghép lại (giữ `device_id`, N2): quầy phụ / điện thoại, không phải thiết bị đang dùng. */
export function canRepair(d: Device): boolean {
  return d.kind !== 'main' && !d.is_current;
}

/**
 * Làm máy dự phòng được (V9): quầy phụ chưa thu hồi. Máy chính chỉ nhận quầy phụ; quầy phải chạy
 * ứng dụng desktop mới sao chép được (máy chính không biết nền tảng của quầy, nên nút có ghi chú).
 */
export function canBeStandby(d: Device): boolean {
  return d.kind === 'counter' && !d.revoked_at;
}
