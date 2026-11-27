import { act, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi as t } from '@/locales/vi';
import { useConnection } from '@/stores/connection';
import { useSession } from '@/stores/session';
import { loginAs, renderMobile, stubApi } from '@/test/mobile';
import { parentPath } from './mobileNav';
import { mobileRoutes } from './mobileRouter';

const OWNER = [
  'product.view',
  'product.edit',
  'purchase.create',
  'stocktake.count',
  'sale.sell',
  'cash.shift',
  'system.settings',
];

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useConnection.getState().reset();
});
afterEach(() => vi.unstubAllGlobals());

describe('mobileRouter', () => {
  it('mobileRouter: chế độ mobile không có route /pos, /shifts, /cash-book, /settings; path lạ về /', async () => {
    const paths = (mobileRoutes[0]?.children ?? []).map((r) => r.path ?? '');
    for (const p of ['pos', 'shifts', 'cash-book', 'settings', 'invoices', 'customers']) {
      expect(paths).not.toContain(p);
    }
    expect(paths).toEqual(
      expect.arrayContaining(['lookup', 'purchases', 'purchases/:id', 'stocktakes', 'more']),
    );

    loginAs(OWNER, 'Chủ');
    stubApi();
    for (const p of ['/pos', '/shifts', '/cash-book', '/settings', '/khong-co']) {
      const view = renderMobile(p);
      expect(await screen.findByRole('heading', { name: t.mobile.titles.home })).toBeTruthy();
      expect(view.router.state.location.pathname).toBe('/');
      view.unmount();
    }
  });
});

describe('MobileLayout', () => {
  it('parentPath: trang con về trang cha, trang cấp một về chọn việc', () => {
    expect(parentPath('/purchases/abc')).toBe('/purchases');
    expect(parentPath('/lookup')).toBe('/');
  });

  it('MobileLayout: nút về hiện ngoài trang chủ; banner mất kết nối hiện dưới đầu trang', async () => {
    loginAs(OWNER, 'Chủ');
    stubApi();
    const { router } = renderMobile('/');
    await screen.findByRole('heading', { name: t.mobile.titles.home });
    expect(screen.queryByRole('link', { name: t.mobile.layout.back })).toBeNull();

    await userEvent.click(screen.getByRole('link', { name: /Tra cứu/ }));
    expect(await screen.findByRole('heading', { name: t.mobile.titles.lookup })).toBeTruthy();
    expect(router.state.location.pathname).toBe('/lookup');
    await userEvent.click(screen.getByRole('link', { name: t.mobile.layout.back }));
    expect(router.state.location.pathname).toBe('/');

    // Chấm trạng thái + banner mất kết nối nằm ngay dưới đầu trang, trên nội dung.
    expect(screen.getByRole('img', { name: t.mobile.layout.status.connecting })).toBeTruthy();
    act(() => useConnection.getState().setStatus('offline', { reason: 'lost', attempt: 1 }));
    const banner = await screen.findByRole('status');
    expect(screen.getByRole('img', { name: t.mobile.layout.status.offline })).toBeTruthy();
    const header = document.querySelector('header')!;
    const main = document.querySelector('main')!;
    expect(header.compareDocumentPosition(banner) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(banner.compareDocumentPosition(main) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(header.className).toContain('pt-safe');

    // Nút tài khoản / thiết bị → trang "Thêm".
    await userEvent.click(screen.getByRole('link', { name: t.mobile.layout.more }));
    expect(await screen.findByRole('heading', { name: t.mobile.titles.more })).toBeTruthy();
    expect(await screen.findByText('Tạp hoá Mẫu')).toBeTruthy();
    expect(screen.getByText(t.thisDevice.title)).toBeTruthy();
  });

  it('MorePage: đăng xuất xoá phiên', async () => {
    loginAs(OWNER, 'Chủ');
    const calls = stubApi();
    renderMobile('/more');
    await userEvent.click(await screen.findByRole('button', { name: t.common.logout }));
    await vi.waitFor(() => expect(useSession.getState().sessionToken).toBeUndefined());
    expect(calls.some((c) => c.method === 'POST' && c.path === '/api/v1/auth/logout')).toBe(true);
  });
});
