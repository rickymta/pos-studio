import { act, fireEvent, screen, within } from '@testing-library/react';
import type * as Native from '@/lib/native';
import { vi as t } from '@/locales/vi';
import { scanFeedback } from '@/lib/scanner/feedback';
import { useToasts } from '@/lib/toast';
import { useConnection } from '@/stores/connection';
import { useSession } from '@/stores/session';
import { fakeScanner as fake } from '@/test/fakeScanner';
import { clients, loginAs, renderMobile } from '@/test/mobile';
import { line, order, OWNER, purchaseServer, WAREHOUSE } from './purchase.fixtures';

vi.mock('@/lib/scanner/feedback', () => ({ scanFeedback: vi.fn() }));
vi.mock(
  '@tauri-apps/plugin-barcode-scanner',
  async () => (await import('@/test/fakeScanner')).fakeScanner,
);
const camera = vi.hoisted(() => ({ on: false }));
vi.mock('@/lib/native', async (orig) => ({
  ...(await orig<typeof Native>()),
  canScanCamera: () => camera.on,
}));

const p = t.mobile.purchase;

function scan(code: string) {
  const input = screen.getByRole('textbox', { name: t.scanner.manualLabel });
  fireEvent.change(input, { target: { value: code } });
  fireEvent.click(screen.getByRole('button', { name: t.scanner.add }));
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useConnection.getState().reset();
  useToasts.setState({ items: [] });
  vi.mocked(scanFeedback).mockClear();
  fake.reset();
  camera.on = false;
  window.history.replaceState({}, '', '/');
});
afterEach(() => vi.unstubAllGlobals());

describe('MobilePurchasePage', () => {
  it('danh sách phiếu nháp; "Tạo phiếu mới" tạo rồi mở phiếu', async () => {
    loginAs(WAREHOUSE, 'thu_kho');
    const srv = purchaseServer(order([line()]));
    const { router } = renderMobile('/purchases');
    const card = await screen.findByRole('link', { name: /PN000001/ });
    expect(card.textContent).toContain(p.noSupplier);
    expect(card.textContent).toContain(p.lineCount(1));
    expect(card.textContent).toContain('160.000đ');
    const list = srv.calls.find((c) => c.path === '/api/v1/purchases' && c.method === 'GET');
    expect(list?.query.get('status')).toBe('draft');

    fireEvent.click(screen.getByRole('button', { name: p.create }));
    await vi.waitFor(() => expect(router.state.location.pathname).toBe('/purchases/po1'));
    expect(srv.calls.filter((c) => c.method === 'POST')).toEqual([
      expect.objectContaining({ path: '/api/v1/purchases', body: {} }),
    ]);
  });

  it('MobilePurchasePage: quét mã lạ → báo lỗi trên trang (và trong lớp phủ camera), không mở sheet', async () => {
    loginAs(OWNER, 'chu');
    purchaseServer();
    renderMobile('/purchases/po1');
    await screen.findByText(p.noLines);
    scan('1111111111116');
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toBe(p.notFound('1111111111116'));
    expect(alert.getAttribute('data-flash')).toBe('error');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(scanFeedback).toHaveBeenCalledWith('error');
  });

  it('camera: mã lạ → lỗi hiện trong lớp phủ, camera quét tiếp', async () => {
    camera.on = true;
    loginAs(OWNER, 'chu');
    purchaseServer();
    renderMobile('/purchases/po1');
    await screen.findByText(p.noLines);
    fireEvent.click(screen.getByRole('button', { name: t.scanner.camera }));
    await vi.waitFor(() => expect(fake.scanning).toBe(true));
    await act(async () => fake.emit('1111111111116'));
    const overlay = document.querySelector<HTMLElement>('[data-scan-overlay]')!;
    await vi.waitFor(() =>
      expect(overlay.querySelector('[data-flash="error"]')?.textContent).toBe(
        p.notFound('1111111111116'),
      ),
    );
    await vi.waitFor(() => expect(fake.scanning).toBe(true));
    expect(screen.queryByRole('dialog', { name: p.sheetTitle })).toBeNull();
  });

  it('MobilePurchasePage: offline → nút quét và Thêm bị khoá; sheet đang mở giữ nguyên dữ liệu', async () => {
    loginAs(OWNER, 'chu');
    purchaseServer();
    renderMobile('/purchases/po1');
    await screen.findByText(p.noLines);
    scan('8930000000028');
    await screen.findByRole('button', { name: p.add });
    const sheet = screen.getByRole('dialog', { name: p.sheetTitle });
    fireEvent.click(within(sheet).getByRole('button', { name: t.mobile.qty.inc }));
    fireEvent.click(within(sheet).getByRole('button', { name: t.mobile.qty.inc }));
    const qty = within(sheet).getByLabelText(p.qty) as HTMLInputElement;
    expect(qty.value).toBe('3');
    const add = () => within(sheet).getByRole('button', { name: p.add }) as HTMLButtonElement;
    expect(add().disabled).toBe(false);

    act(() => useConnection.getState().setStatus('offline', { reason: 'lost', attempt: 1 }));
    expect(add().disabled).toBe(true);
    expect(within(sheet).getByRole('alert').textContent).toBe(t.connection.writeLocked);
    expect(qty.value).toBe('3');
    // Ô nhập mã của trang cũng bị khoá.
    const input = document.querySelector<HTMLInputElement>(
      `input[aria-label="${t.scanner.manualLabel}"]`,
    );
    expect(input?.disabled).toBe(true);

    act(() => useConnection.getState().setStatus('online', { attempt: 0 }));
    expect(add().disabled).toBe(false);
    expect(qty.value).toBe('3');
  });

  it('MobilePurchasePage: purchase.changed báo phiếu đã hoàn thành → chỉ đọc', async () => {
    loginAs(OWNER, 'chu');
    const srv = purchaseServer(order([line()]));
    renderMobile('/purchases/po1');
    await screen.findByText('Pepsi lon');
    expect(screen.getByRole('textbox', { name: t.scanner.manualLabel })).toBeTruthy();

    // Máy khác hoàn thành phiếu; sự kiện `purchase.changed` làm mới key `purchase`.
    srv.order = { ...srv.order, status: 'completed' };
    await act(() => clients.qc!.invalidateQueries({ queryKey: ['purchase'] }));
    expect(
      await screen.findByText(t.purchasing.form.readOnlyCompleted, { selector: '[role=status]' }),
    ).toBeTruthy();
    expect(screen.queryByRole('textbox', { name: t.scanner.manualLabel })).toBeNull();
    expect(screen.queryByRole('combobox')).toBeNull();
    expect(screen.queryByRole('button', { name: p.complete })).toBeNull();
    // Dòng không bấm để sửa được nữa.
    expect(screen.queryByRole('button', { name: /Pepsi lon/ })).toBeNull();
  });

  it('chạm dòng → sửa số lượng (PATCH) hoặc xoá dòng', async () => {
    loginAs(WAREHOUSE, 'thu_kho');
    const srv = purchaseServer(order([line()]));
    renderMobile('/purchases/po1');
    fireEvent.click(await screen.findByRole('button', { name: /Pepsi lon/ }));
    let sheet = await screen.findByRole('dialog', { name: p.editTitle });
    fireEvent.click(within(sheet).getByRole('button', { name: t.mobile.qty.inc }));
    fireEvent.click(within(sheet).getByRole('button', { name: p.save }));
    expect(await screen.findByText(p.saved)).toBeTruthy();
    expect(srv.calls.find((c) => c.method === 'PATCH')?.body).toEqual({ qty_milli: 2000 });
    expect(screen.getByText('2 thùng')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /Pepsi lon/ }));
    sheet = await screen.findByRole('dialog', { name: p.editTitle });
    fireEvent.click(within(sheet).getByRole('button', { name: p.removeLine }));
    const confirm = await screen.findByRole('alertdialog', { name: p.removeTitle('Pepsi lon') });
    fireEvent.click(within(confirm).getByRole('button', { name: p.removeLine }));
    expect(await screen.findByText(p.noLines)).toBeTruthy();
    expect(srv.calls.some((c) => c.method === 'DELETE')).toBe(true);
  });
});
