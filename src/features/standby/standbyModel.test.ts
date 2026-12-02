import type { StandbyInfo } from '@/lib/native';
import { vi as t } from '@/locales/vi';
import {
  formatDuration,
  formatLag,
  mainStandbyLabel,
  promoteBlockers,
  promoteErrorMessage,
  standbyStateLabel,
  standbyWarnings,
  storeNameMatches,
} from './standbyModel';
import type { StandbyStatusDto } from './standbyModel';

const NOW = Date.parse('2026-12-02T10:00:00Z');

const REPLICA = {
  store_id: 's1',
  store_name: 'Tạp hoá Mẫu',
  last_seq: 42,
  applied_at: '2026-12-02T09:59:50Z',
  source_url: 'http://192.168.1.10:47615',
};

function standby(over: Partial<StandbyStatusDto>): StandbyStatusDto {
  return {
    acked_seq: 10,
    connected: true,
    device_id: 'q1',
    head_seq: 10,
    lag_rows: 0,
    name: 'Quầy 1',
    since: '2026-12-01T00:00:00Z',
    state: 'streaming',
    ...over,
  };
}

describe('standbyModel', () => {
  it('formatLag và nhãn trạng thái; promoteBlockers khi chưa có bản sao', () => {
    expect(formatDuration(5)).toBe('5 giây');
    expect(formatDuration(125)).toBe('2 phút');
    expect(formatDuration(3 * 3600 + 5 * 60)).toBe('3 giờ 5 phút');
    expect(formatDuration(7200)).toBe('2 giờ');
    expect(formatLag(0, null)).toBe(t.standby.caughtUp);
    expect(formatLag(12, 90)).toBe('12 thay đổi chưa sao, chậm 1 phút');
    expect(formatLag(3, null)).toBe('3 thay đổi chưa sao');

    const st = (state: StandbyInfo['state']) => standbyStateLabel({ state });
    expect(st({ kind: 'streaming' })).toBe('Đang sao chép');
    expect(st({ kind: 'not_standby' })).toBe(t.standby.states.notStandby);
    expect(st({ kind: 'snapshot', received: 1024 * 1024, total: 10 * 1024 * 1024 })).toBe(
      'Đang chụp dữ liệu 1 MB / 10 MB',
    );
    expect(st({ kind: 'paused', code: 'SCHEMA_MISMATCH' })).toContain(
      'cập nhật máy chính trước rồi tới máy này',
    );
    expect(st({ kind: 'paused', code: 'LA' })).toBe('Tạm dừng (LA)');
    expect(mainStandbyLabel({ state: 'lagging' })).toBe('Chậm');

    expect(promoteBlockers({ replica: null }, NOW)).toEqual({
      canPromote: false,
      block: t.standby.noReplicaBlock,
      warnings: [],
    });
    expect(promoteBlockers({ replica: REPLICA }, NOW)).toEqual({ canPromote: true, warnings: [] });
    // Bản sao hơn 24 giờ không cập nhật: vẫn nâng được, kèm cảnh báo đỏ.
    expect(
      promoteBlockers({ replica: { ...REPLICA, applied_at: '2026-11-30T09:00:00Z' } }, NOW),
    ).toEqual({ canPromote: true, warnings: [t.standby.staleReplica] });
    expect(promoteBlockers({ replica: { ...REPLICA, store_name: null } }, NOW).canPromote).toBe(
      false,
    );
  });

  it('storeNameMatches như vỏ; lời giải thích lỗi nâng; cảnh báo banner', () => {
    expect(storeNameMatches('  tạp  HOÁ mẫu ', 'Tạp hoá Mẫu')).toBe(true);
    expect(storeNameMatches('Tạp hoá', 'Tạp hoá Mẫu')).toBe(false);
    expect(storeNameMatches('', '')).toBe(false);
    expect(promoteErrorMessage('MAIN_STILL_RUNNING')).toBe(t.promote.errors.MAIN_STILL_RUNNING);
    expect(promoteErrorMessage('XYZ')).toBe(t.promote.failed('XYZ'));

    expect(standbyWarnings(undefined)).toEqual([]);
    expect(standbyWarnings({ standby: standby({}) })).toEqual([]);
    expect(
      standbyWarnings({ standby: standby({ state: 'lagging', lag_rows: 4, lag_seconds: 75 }) }),
    ).toEqual(['Máy dự phòng Quầy 1 chậm: 4 thay đổi chưa sao, chậm 1 phút.']);
    const [w] = standbyWarnings({
      standby: standby({ state: 'disconnected', disconnected_at: '2026-12-02T08:00:00Z' }),
    });
    expect(w).toContain('Máy dự phòng Quầy 1 mất kết nối từ');
  });
});
