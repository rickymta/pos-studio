import { fireEvent, screen, within } from '@testing-library/react';
import type * as RetryWrite from '@/lib/api/retryWrite';
import { vi as t } from '@/locales/vi';
import { scanFeedback } from '@/lib/scanner/feedback';
import { useToasts } from '@/lib/toast';
import { useConnection } from '@/stores/connection';
import { useSession } from '@/stores/session';
import { json, loginAs, renderMobile } from '@/test/mobile';
import { OWNER, purchaseServer, WAREHOUSE } from './purchase.fixtures';

vi.mock('@/lib/scanner/feedback', () => ({ scanFeedback: vi.fn() }));
// Gửi lại ngay, không chờ 1 s / 3 s.
vi.mock('@/lib/api/retryWrite', async (orig) => {
  const m = await orig<typeof RetryWrite>();
  return {
    ...m,
    sendWithRetry: <T,>(run: (id: string) => Promise<T>) =>
      m.sendWithRetry(run, { sleep: () => Promise.resolve() }),
  };
});

const p = t.mobile.purchase;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

function scan(code: string) {
  const input = screen.getByRole('textbox', { name: t.scanner.manualLabel });
  fireEvent.change(input, { target: { value: code } });
  fireEvent.click(screen.getByRole('button', { name: t.scanner.add }));
}

/** Thẻ hàng đã nạp xong (lúc đang tải hàng là một sheet khác, cùng tiêu đề). */
async function formSheet() {
  await screen.findByRole('button', { name: p.add });
  return screen.getByRole('dialog', { name: p.sheetTitle });
}

async function openSheet(code: string) {
  await screen.findByText(p.noLines);
  scan(code);
  return formSheet();
}

const addBtn = (sheet: HTMLElement) =>
  within(sheet).getByRole('button', { name: p.add }) as HTMLButtonElement;

const lineCalls = (srv: ReturnType<typeof purchaseServer>) =>
  srv.calls.filter((c) => c.method === 'POST' && c.path === '/api/v1/purchases/po1/lines');

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useConnection.getState().reset();
  useToasts.setState({ items: [] });
  vi.mocked(scanFeedback).mockClear();
});
afterEach(() => vi.unstubAllGlobals());

describe('ScanLineSheet', () => {
  it('ScanLineSheet: hàng theo lô thiếu HSD → nút Thêm bị khoá và báo "cần hạn sử dụng"; có HSD → gửi lot_no, expiry_date, merge true, request_id', async () => {
    loginAs(OWNER, 'chu');
    const srv = purchaseServer();
    renderMobile('/purchases/po1');
    const sheet = await openSheet('8934588012345');

    expect(within(sheet).getByText('Coca-Cola')).toBeTruthy();
    // Mã thùng → đơn vị thùng; chai không nhập được nên không có nút.
    expect(within(sheet).getByRole('button', { name: 'thùng' }).getAttribute('aria-pressed')).toBe(
      'true',
    );
    expect(within(sheet).queryByRole('button', { name: 'chai' })).toBeNull();
    expect(addBtn(sheet).disabled).toBe(true);
    expect(within(sheet).getByText(p.needExpiry)).toBeTruthy();

    fireEvent.change(within(sheet).getByLabelText(p.expiry), { target: { value: '2027-01-31' } });
    fireEvent.change(within(sheet).getByLabelText(p.lotNo), { target: { value: ' L9 ' } });
    fireEvent.click(within(sheet).getByRole('button', { name: t.mobile.qty.inc }));
    expect(addBtn(sheet).disabled).toBe(false);
    fireEvent.click(addBtn(sheet));

    expect(await screen.findByText(p.added('2 thùng', 'Coca-Cola'))).toBeTruthy();
    expect(screen.queryByRole('dialog', { name: p.sheetTitle })).toBeNull();
    const [post] = lineCalls(srv);
    const body = post!.body as Record<string, unknown>;
    expect(body).toEqual({
      product_id: 'p1',
      unit_id: 'u-thung',
      qty_milli: 2000,
      expiry_date: '2027-01-31',
      lot_no: 'L9',
      merge: true,
      request_id: expect.stringMatching(UUID) as unknown,
    });
    // Giá chưa sửa: không gửi, máy chính dùng giá nhập gần nhất.
    expect(body).not.toHaveProperty('unit_price');
    expect(scanFeedback).toHaveBeenCalledWith('ok');
  });

  it('ScanLineSheet: thu_kho (không view_cost) không thấy ô giá và không gửi unit_price', async () => {
    // Không có product.view_cost: không có giá.
    loginAs(['product.view', 'purchase.create'], 'kho2');
    let srv = purchaseServer();
    let view = renderMobile('/purchases/po1');
    let sheet = await openSheet('8930000000011');
    expect(within(sheet).getByRole('button', { name: 'lon' }).getAttribute('aria-pressed')).toBe(
      'true',
    );
    expect(within(sheet).queryByLabelText(p.price)).toBeNull();
    expect(within(sheet).queryByText(p.lastPrice)).toBeNull();
    expect(within(sheet).queryByText(p.lineTotal)).toBeNull();
    fireEvent.click(addBtn(sheet));
    await screen.findByText(p.added('1 lon', 'Pepsi lon'));
    expect(lineCalls(srv)[0]!.body).not.toHaveProperty('unit_price');
    view.unmount();

    // Thủ kho dựng sẵn (view_cost, không edit_cost): giá chỉ đọc, vẫn không gửi giá.
    loginAs(WAREHOUSE, 'thu_kho');
    srv = purchaseServer();
    view = renderMobile('/purchases/po1');
    sheet = await openSheet('8930000000028');
    expect(within(sheet).queryByLabelText(p.price)).toBeNull();
    expect(sheet.querySelector('[data-price]')?.textContent).toBe('160.000đ');
    // Đổi đơn vị: giá theo đơn vị mới.
    fireEvent.click(within(sheet).getByRole('button', { name: 'lon' }));
    expect(sheet.querySelector('[data-price]')?.textContent).toBe('7.000đ');
    fireEvent.click(addBtn(sheet));
    await screen.findByText(p.added('1 lon', 'Pepsi lon'));
    expect(lineCalls(srv)[0]!.body).not.toHaveProperty('unit_price');
    view.unmount();

    // Có purchase.edit_cost: sửa được, giá đã sửa thì gửi.
    loginAs(OWNER, 'chu');
    srv = purchaseServer();
    renderMobile('/purchases/po1');
    sheet = await openSheet('8930000000028');
    const price = within(sheet).getByLabelText(p.price);
    fireEvent.focus(price);
    fireEvent.change(price, { target: { value: '155000' } });
    fireEvent.click(addBtn(sheet));
    await screen.findByText(p.added('1 thùng', 'Pepsi lon'));
    expect(lineCalls(srv)[0]!.body).toMatchObject({ unit_price: 155_000, unit_id: 'u-pthung' });
  });

  it('ScanLineSheet: NETWORK_ERROR rồi thành công → hai POST cùng request_id; WRITE_UNCERTAIN → toast và tải lại phiếu', async () => {
    loginAs(OWNER, 'chu');
    const srv = purchaseServer();
    let failures = 1;
    const ok = srv.onAddLine;
    srv.onAddLine = () => {
      if (failures > 0) {
        failures -= 1;
        return Promise.reject(new TypeError('Failed to fetch'));
      }
      return ok ? ok({} as never) : json(200, srv.order);
    };
    renderMobile('/purchases/po1');
    let sheet = await openSheet('8930000000011');
    fireEvent.click(addBtn(sheet));
    await screen.findByText(p.added('1 lon', 'Pepsi lon'));
    const posts = lineCalls(srv);
    expect(posts).toHaveLength(2);
    const ids = posts.map((c) => (c.body as { request_id: string }).request_id);
    expect(ids[0]).toMatch(UUID);
    expect(ids[1]).toBe(ids[0]);

    // Mạng đứt cả 3 lần: báo chưa rõ, tải lại phiếu, không gửi thêm.
    failures = 99;
    const getsBefore = srv.calls.filter(
      (c) => c.method === 'GET' && c.path === '/api/v1/purchases/po1',
    ).length;
    scan('8930000000011');
    sheet = await formSheet();
    fireEvent.click(addBtn(sheet));
    expect(await screen.findByText(p.uncertain)).toBeTruthy();
    expect(lineCalls(srv)).toHaveLength(5);
    const lastIds = lineCalls(srv)
      .slice(2)
      .map((c) => (c.body as { request_id: string }).request_id);
    expect(new Set(lastIds).size).toBe(1);
    expect(lastIds[0]).not.toBe(ids[0]);
    expect(screen.queryByRole('dialog', { name: p.sheetTitle })).toBeNull();
    await vi.waitFor(() =>
      expect(
        srv.calls.filter((c) => c.method === 'GET' && c.path === '/api/v1/purchases/po1').length,
      ).toBeGreaterThan(getsBefore),
    );
    expect(scanFeedback).toHaveBeenCalledWith('error');
  });
});
