import { useSession } from '@/stores/session';
import { isStale, isStaleHealth, knownEpoch, noteEpoch } from './epochFence';

const H = {
  api_version: '1',
  app_version: '0.1.0',
  setup_required: false,
  status: 'ok' as const,
  store_id: 's1',
};

beforeEach(() => useSession.setState(useSession.getInitialState(), true));

describe('epochFence', () => {
  it('đã thấy kỷ nguyên 2 → máy kỷ nguyên 1 là stale; kỷ nguyên mới cao hơn được ghi nhớ', () => {
    // Chưa thấy gì: không chặn.
    expect(isStale('s1', 1)).toBe(false);
    noteEpoch('s1', 2);
    expect(isStale('s1', 1)).toBe(true);
    expect(isStale('s1', 2)).toBe(false);
    expect(isStale('s1', 3)).toBe(false);
    // Cửa hàng khác không bị ảnh hưởng; thiếu kỷ nguyên (máy cũ chưa có M7) không chặn.
    expect(isStale('s2', 1)).toBe(false);
    expect(isStale('s1', null)).toBe(false);

    noteEpoch('s1', 3);
    expect(knownEpoch('s1')).toBe(3);
    expect(isStale('s1', 2)).toBe(true);
    // Không giảm.
    noteEpoch('s1', 1);
    expect(knownEpoch('s1')).toBe(3);
    // Lưu cùng `pos.session`.
    expect(JSON.parse(localStorage.getItem('pos.session') ?? '{}').state.knownEpoch).toEqual({
      s1: 3,
    });
    // Quên máy chính / ghép lại vẫn giữ kỷ nguyên đã thấy.
    useSession.getState().clearDevice();
    expect(knownEpoch('s1')).toBe(3);
  });

  it('isStaleHealth: status superseded hoặc kỷ nguyên thấp hơn', () => {
    expect(isStaleHealth({ ...H, main_epoch: 1 })).toBe(false);
    expect(isStaleHealth({ ...H, status: 'superseded', main_epoch: 5 })).toBe(true);
    noteEpoch('s1', 2);
    expect(isStaleHealth({ ...H, main_epoch: 1 })).toBe(true);
    expect(isStaleHealth({ ...H, main_epoch: 2 })).toBe(false);
  });
});
