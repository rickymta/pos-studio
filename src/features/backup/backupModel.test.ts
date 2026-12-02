import { vi as t } from '@/locales/vi';
import {
  backupKindLabel,
  backupWarnings,
  formatBytes,
  nextDailyRun,
  validateDailyAt,
} from './backupModel';
import type { BackupOverview } from './backupModel';

function overview(over: Partial<BackupOverview> = {}): BackupOverview {
  return {
    items: [],
    settings: { enabled: true, keep: 30, daily_at: '22:00', on_shift_close: true, dir: null },
    status: { dir_effective: 'D:\\Sao luu', running: false, clock_behind: false },
    ...over,
  };
}

function item(kind: 'daily' | 'manual' | 'pre_migrate', createdAt: string) {
  return {
    file_name: `${kind}-${createdAt}.posbak`,
    created_at: createdAt,
    kind,
    images_included: false,
    size_bytes: 1000,
  };
}

const NOW = new Date('2026-12-02T10:00:00Z');

describe('backupModel', () => {
  it('validateDailyAt nhận 00:00–23:59, từ chối 24:00 / 7:5', () => {
    for (const ok of ['00:00', '07:05', '22:00', '23:59']) expect(validateDailyAt(ok)).toBe(true);
    for (const bad of ['24:00', '7:5', '07:60', '7:05', '', 'ab:cd', '07:05:00']) {
      expect(validateDailyAt(bad)).toBe(false);
    }
  });

  it('formatBytes và nhãn loại', () => {
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(1536)).toBe('1,5 KB');
    expect(formatBytes(25 * 1024 * 1024)).toBe('25 MB');
    expect(formatBytes(1.25 * 1024 ** 3)).toBe('1,25 GB');
    expect(backupKindLabel('shift_close')).toBe(t.backup.kinds.shift_close);
    expect(backupKindLabel(null)).toBe('—');
  });

  it('nextDailyRun: hôm nay chưa tới giờ / đã chạy hôm nay / quá giờ chưa chạy (chạy bù)', () => {
    const morning = new Date(2026, 11, 2, 9, 0);
    expect(nextDailyRun(morning, '22:00', '2026-12-01')).toEqual(new Date(2026, 11, 2, 22, 0));
    const night = new Date(2026, 11, 2, 23, 0);
    expect(nextDailyRun(night, '22:00', '2026-12-02')).toEqual(new Date(2026, 11, 3, 22, 0));
    // Quá giờ mà hôm nay chưa có bản: máy chính chạy bù ngay.
    expect(nextDailyRun(night, '22:00', '2026-12-01')).toEqual(night);
    expect(nextDailyRun(night, '22:00', null)).toEqual(night);
    expect(nextDailyRun(night, 'hỏng', null)).toBeNull();
  });

  it('backupWarnings: không có bản tự động 37 giờ → cảnh báo; thư mục cùng ổ → cảnh báo', () => {
    const old = new Date(NOW.getTime() - 37 * 3600_000).toISOString();
    const fresh = new Date(NOW.getTime() - 2 * 3600_000).toISOString();
    const kinds = (o: BackupOverview) => backupWarnings(o, NOW).map((w) => w.kind);

    expect(kinds(overview({ items: [item('daily', old)] }))).toEqual(['stale']);
    // Bản tay mới không thay được bản tự động.
    expect(kinds(overview({ items: [item('manual', fresh), item('daily', old)] }))).toEqual([
      'stale',
    ]);
    expect(kinds(overview({ items: [item('daily', fresh)] }))).toEqual([]);
    // Chưa có bản tự động nào: chỉ cảnh báo khi máy đã chạy hơn 36 giờ (có bản khác cũ hơn).
    expect(kinds(overview({ items: [item('pre_migrate', fresh)] }))).toEqual([]);
    expect(kinds(overview({ items: [item('pre_migrate', old)] }))).toEqual(['stale']);
    // Tắt tự sao lưu.
    const off = overview({ items: [item('daily', old)] });
    off.settings.enabled = false;
    expect(kinds(off)).toEqual(['disabled']);

    const sameDisk = backupWarnings(
      overview({
        items: [item('daily', fresh)],
        status: {
          dir_effective: 'C:\\data\\backups',
          running: false,
          clock_behind: false,
          dir_warning: 'same_disk_as_data',
          last_error: { at: fresh, message: 'Ổ đầy' },
        },
      }),
      NOW,
    );
    expect(sameDisk.map((w) => [w.kind, w.severity])).toEqual([
      ['error', 'warn'],
      ['sameDisk', 'info'],
    ]);
    expect(sameDisk[0]!.message).toBe(t.backup.warnings.error('Ổ đầy'));
    expect(
      backupWarnings(
        overview({
          items: [item('daily', fresh)],
          status: {
            dir_effective: 'x',
            running: false,
            clock_behind: false,
            dir_warning: 'unavailable',
          },
        }),
        NOW,
      ).map((w) => w.kind),
    ).toEqual(['dirUnavailable']);
    // Giờ máy lùi so với bản mới nhất → cảnh báo (cả ở banner).
    const behind = backupWarnings(
      overview({
        items: [item('daily', fresh)],
        status: { dir_effective: 'x', running: false, clock_behind: true },
      }),
      NOW,
    );
    expect(behind.map((w) => [w.kind, w.severity])).toEqual([['clockBehind', 'warn']]);
    expect(behind[0]!.message).toBe(t.backup.warnings.clockBehind);
  });
});
