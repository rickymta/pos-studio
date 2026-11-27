import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { loginAs, renderMobile, stubApi } from '@/test/mobile';

const h = t.mobile.home;

/** Quyền của vai trò dựng sẵn (`pos-core/src/auth/setup.rs`). */
const WAREHOUSE = [
  'product.view',
  'product.edit',
  'product.view_cost',
  'purchase.create',
  'purchase.return',
  'stocktake.count',
  'partner.view',
  'partner.edit',
];
const CASHIER = [
  'product.view',
  'sale.sell',
  'sale.discount',
  'sale.return',
  'partner.view',
  'partner.edit',
  'cash.shift',
];

const tile = (name: string) => screen.queryByRole('link', { name: new RegExp(`^${name}`) });

beforeEach(() => useSession.setState(useSession.getInitialState(), true));
afterEach(() => vi.unstubAllGlobals());

describe('HomePage', () => {
  it('HomePage: thu_kho thấy Tra cứu, Nhập hàng, Kiểm kho; thu_ngan không có Nhập hàng / Kiểm kho', async () => {
    loginAs(WAREHOUSE, 'thu_kho');
    stubApi();
    const view = renderMobile('/');
    expect(await screen.findByText(h.hello('thu_kho'))).toBeTruthy();
    for (const name of [h.lookup, h.purchase, h.stocktake, h.photos]) {
      expect(tile(name)).not.toBeNull();
    }
    expect(tile(h.purchase)?.getAttribute('href')).toBe('/purchases');
    view.unmount();

    loginAs(CASHIER, 'thu_ngan');
    renderMobile('/');
    await screen.findByText(h.hello('thu_ngan'));
    expect(tile(h.lookup)).not.toBeNull();
    expect(tile(h.purchase)).toBeNull();
    expect(tile(h.stocktake)).toBeNull();
    expect(tile(h.photos)).toBeNull();
    // Không có lối vào bán hàng / ca / quỹ trên điện thoại (A4).
    expect(screen.queryByRole('link', { name: /Bán hàng|Ca làm việc|Sổ quỹ/ })).toBeNull();
  });

  it('HomePage: không quyền nào → thông báo và nút đăng xuất', async () => {
    loginAs(['partner.view'], 'khach');
    stubApi();
    renderMobile('/');
    expect(await screen.findByText(h.noTasks)).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: t.common.logout }));
    await vi.waitFor(() => expect(useSession.getState().sessionToken).toBeUndefined());
  });
});
