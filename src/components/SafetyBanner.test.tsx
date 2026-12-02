import { render, screen } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { json, loginAs, stubApi } from '@/test/mobile';
import { SafetyBanner } from './SafetyBanner';

const old = new Date(Date.now() - 40 * 3600_000).toISOString();

function mount() {
  const router = createMemoryRouter([{ path: '/', element: <SafetyBanner /> }]);
  return render(
    <ApiProvider baseUrl="http://127.0.0.1:47615" mode="main">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

beforeEach(() => useSession.setState(useSession.getInitialState(), true));
afterEach(() => vi.unstubAllGlobals());

describe('SafetyBanner', () => {
  it('chỉ hiện cho system.backup; hiện cảnh báo sao lưu quá hạn', async () => {
    const handler = stubApi((c) => {
      if (c.path === '/api/v1/backups') {
        return json(200, {
          items: [
            {
              file_name: 'a.posbak',
              created_at: old,
              kind: 'daily',
              images_included: false,
              size_bytes: 1,
            },
          ],
          settings: { enabled: true, keep: 30, daily_at: '22:00', on_shift_close: true },
          // Cùng ổ chỉ là thông tin: không lên banner.
          status: {
            dir_effective: 'x',
            running: false,
            clock_behind: false,
            dir_warning: 'same_disk_as_data',
          },
        });
      }
      if (c.path === '/api/v1/replica/status') {
        return json(200, {
          standby: null,
          conflict: {
            kind: 'another_main',
            url: 'http://192.168.1.20:47615',
            epoch: 1,
            detected_at: old,
          },
        });
      }
      return undefined;
    });

    loginAs(['sale.sell'], 'Thu ngân', 'Thu ngân');
    const a = mount();
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByRole('alert')).toBeNull();
    expect(handler.some((c) => c.path === '/api/v1/backups')).toBe(false);
    a.unmount();

    loginAs(['system.backup'], 'Chủ', 'Chủ cửa hàng');
    mount();
    const banner = await screen.findByRole('alert', { name: t.safety.title });
    expect(await screen.findByText(t.backup.warnings.stale)).toBeTruthy();
    expect(
      await screen.findByText(t.safety.conflictAnother('http://192.168.1.20:47615')),
    ).toBeTruthy();
    expect(screen.queryByText(t.backup.warnings.sameDisk)).toBeNull();
    expect(banner.querySelector('a')?.getAttribute('href')).toBe('/backup');
  });
  it('máy dự phòng chậm / mất kết nối lên banner; đang sao chép thì không', async () => {
    let state = 'streaming';
    stubApi((c) => {
      if (c.path === '/api/v1/backups') return json(500, { code: 'X', message: 'x' });
      if (c.path === '/api/v1/replica/status') {
        return json(200, {
          standby: {
            device_id: 'q1',
            name: 'Quầy 1',
            state,
            connected: state !== 'disconnected',
            acked_seq: 1,
            head_seq: 5,
            lag_rows: 4,
            lag_seconds: 125,
            since: old,
            disconnected_at: state === 'disconnected' ? old : null,
          },
          conflict: null,
        });
      }
      return undefined;
    });
    loginAs(['system.backup'], 'Chủ', 'Chủ cửa hàng');
    const a = mount();
    await new Promise((r) => setTimeout(r, 30));
    expect(screen.queryByRole('alert')).toBeNull();
    a.unmount();

    state = 'lagging';
    const b = mount();
    expect(
      await screen.findByText('Máy dự phòng Quầy 1 chậm: 4 thay đổi chưa sao, chậm 2 phút.'),
    ).toBeTruthy();
    b.unmount();

    state = 'disconnected';
    mount();
    expect(await screen.findByText(/^Máy dự phòng Quầy 1 mất kết nối từ/)).toBeTruthy();
  });
});
