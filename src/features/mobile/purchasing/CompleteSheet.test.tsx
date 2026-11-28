import { fireEvent, screen, within } from '@testing-library/react';
import { vi as t } from '@/locales/vi';
import { useToasts } from '@/lib/toast';
import { useConnection } from '@/stores/connection';
import { useSession } from '@/stores/session';
import { json, loginAs, renderMobile } from '@/test/mobile';
import { line, order, OWNER, purchaseServer, WAREHOUSE } from './purchase.fixtures';

vi.mock('@/lib/scanner/feedback', () => ({ scanFeedback: vi.fn() }));

const p = t.mobile.purchase;

const cocaLine = (expiry: string | null) =>
  line({
    id: 'l2',
    product_id: 'p1',
    product_name: 'Coca-Cola',
    sku: 'SP000001',
    track_lot: true,
    unit_id: 'u-thung',
    unit_name: 'thùng',
    expiry_date: expiry,
    unit_price: 180_000,
    line_total: 180_000,
  });

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useConnection.getState().reset();
  useToasts.setState({ items: [] });
});
afterEach(() => vi.unstubAllGlobals());

describe('CompleteSheet', () => {
  it('CompleteSheet: không có purchase.complete thì không hiện; thiếu HSD chặn; đủ → PATCH rồi POST complete', async () => {
    // Thủ kho: không có purchase.complete.
    loginAs(WAREHOUSE, 'thu_kho');
    purchaseServer(order([line()]));
    const first = renderMobile('/purchases/po1');
    await screen.findByText('Pepsi lon');
    expect(screen.queryByRole('button', { name: p.complete })).toBeNull();
    first.unmount();

    // Chủ: dòng hàng theo lô thiếu HSD → liệt kê và chặn.
    loginAs(OWNER, 'chu');
    purchaseServer(order([line(), cocaLine(null)]));
    let view = renderMobile('/purchases/po1');
    fireEvent.click(await screen.findByRole('button', { name: p.complete }));
    let sheet = await screen.findByRole('dialog', { name: p.completeTitle('PN000001') });
    const alert = within(sheet).getByRole('alert');
    expect(alert.textContent).toContain(p.missingExpiry);
    expect(alert.textContent).toContain('Coca-Cola');
    expect(alert.textContent).not.toContain('Pepsi');
    const done = () => within(sheet).getByRole('button', { name: p.complete }) as HTMLButtonElement;
    expect(done().disabled).toBe(true);
    view.unmount();

    // Đủ HSD: còn nợ thì phải chọn NCC; trả đủ thì không cần.
    const srv = purchaseServer(order([line(), cocaLine('2027-01-31')]));
    view = renderMobile('/purchases/po1');
    fireEvent.click(await screen.findByRole('button', { name: p.complete }));
    sheet = await screen.findByRole('dialog', { name: p.completeTitle('PN000001') });
    expect(within(sheet).getAllByText('340.000đ')).toHaveLength(3); // tổng hàng, cần trả, nợ
    expect(done().disabled).toBe(true);
    expect(within(sheet).getByText(t.purchasing.form.errors.needSupplier)).toBeTruthy();
    const supplier = within(sheet).getByLabelText(p.supplier) as HTMLSelectElement;
    await within(sheet).findByRole('option', { name: 'NCC Một' });
    fireEvent.change(supplier, { target: { value: 's1' } });
    fireEvent.click(within(sheet).getByRole('button', { name: p.payFull }));
    fireEvent.click(within(sheet).getByRole('button', { name: t.purchasing.payMethod.transfer }));
    expect(done().disabled).toBe(false);
    fireEvent.click(done());

    await vi.waitFor(() => expect(view.router.state.location.pathname).toBe('/purchases'));
    const writes = srv.calls.filter((c) => c.method !== 'GET');
    expect(writes.map((c) => `${c.method} ${c.path}`)).toEqual([
      'PATCH /api/v1/purchases/po1',
      'POST /api/v1/purchases/po1/complete',
    ]);
    expect(writes[0]!.body).toEqual({
      supplier_id: 's1',
      paid: 340_000,
      paid_method: 'transfer',
    });
    expect(await screen.findByText(t.purchasing.form.completed)).toBeTruthy();
  });

  it('lỗi của máy chính hiện nguyên văn, sheet giữ nguyên', async () => {
    loginAs(OWNER, 'chu');
    const srv = purchaseServer(order([line()], { supplier_id: 's1', supplier_name: 'NCC Một' }));
    srv.onComplete = () =>
      json(422, {
        code: 'VALIDATION_FAILED',
        message: 'x',
        details: { field: 'lines', reason: 'Hàng Pepsi lon đã ngừng nhập' },
      });
    renderMobile('/purchases/po1');
    fireEvent.click(await screen.findByRole('button', { name: p.complete }));
    const sheet = await screen.findByRole('dialog', { name: p.completeTitle('PN000001') });
    fireEvent.click(within(sheet).getByRole('button', { name: p.complete }));
    expect((await within(sheet).findByRole('alert')).textContent).toBe(
      'Hàng Pepsi lon đã ngừng nhập',
    );
  });
});
