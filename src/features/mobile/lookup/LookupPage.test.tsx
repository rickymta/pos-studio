import { act, fireEvent, screen, within } from '@testing-library/react';
import type * as Native from '@/lib/native';
import { vi as t } from '@/locales/vi';
import { useToasts } from '@/lib/toast';
import { scanFeedback } from '@/lib/scanner/feedback';
import { useSession } from '@/stores/session';
import { fakeScanner as fake } from '@/test/fakeScanner';
import { clients, json, loginAs, renderMobile, stubApi } from '@/test/mobile';
import type { Call } from '@/test/mobile';
import { COCA, COCA_HIT, COCA_LOTS, RICE } from './lookup.fixtures';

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

const l = t.mobile.lookup;

function api(over: Partial<Record<string, () => Response>> = {}) {
  return stubApi((c: Call) => {
    const key = `${c.method} ${c.path}`;
    const h = over[key];
    if (h) return h();
    if (key === 'GET /api/v1/barcodes/8934588012345') return json(200, COCA_HIT);
    if (key === 'GET /api/v1/barcodes/8930000000002')
      return json(200, { ...COCA_HIT, product_id: 'p2', unit_id: 'u-bao', unit_name: 'bao' });
    if (key === 'GET /api/v1/products/p1') return json(200, COCA);
    if (key === 'GET /api/v1/stock/p1/lots') return json(200, COCA_LOTS);
    if (key === 'GET /api/v1/products/p2') return json(200, RICE);
    if (key === 'GET /api/v1/stock/p2/lots') return json(200, []);
    return undefined;
  });
}

function scan(code: string) {
  const input = screen.getByRole('textbox', { name: t.scanner.manualLabel });
  fireEvent.change(input, { target: { value: code } });
  fireEvent.click(screen.getByRole('button', { name: l.submit }));
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useToasts.setState({ items: [] });
  vi.mocked(scanFeedback).mockClear();
  fake.reset();
  camera.on = false;
  window.history.replaceState({}, '', '/');
  loginAs(['product.view']);
});
afterEach(() => vi.unstubAllGlobals());

describe('LookupPage', () => {
  it('LookupPage: quét mã thùng → giá thùng tô đậm, tồn "9 thùng 18 chai", lô sắp hết hạn có nhãn', async () => {
    const calls = api();
    renderMobile('/lookup');
    expect(await screen.findByText(l.empty)).toBeTruthy();
    scan('8934588012345');

    const card = await screen.findByRole('region', { name: 'Coca-Cola' });
    const scanned = card.querySelector('[data-scanned="true"]') as HTMLElement;
    expect(scanned.textContent).toBe('thùng230.000đ');
    expect(scanned.className).toContain('font-bold');
    // Đơn vị bán mặc định đứng đầu, không tô.
    const prices = within(card).getAllByRole('listitem');
    expect(prices[0]!.textContent).toBe('chai10.000đ');
    expect(prices[0]!.getAttribute('data-scanned')).toBeNull();

    await vi.waitFor(() =>
      expect(card.querySelector('[data-stock]')?.textContent).toBe('9 thùng 18 chai'),
    );
    const expiring = card.querySelector('[data-status="expiring"]') as HTMLElement;
    expect(expiring.textContent).toContain('L01');
    expect(expiring.textContent).toContain('05/12/2026');
    expect(expiring.textContent).toContain(`${t.lotStatus.expiring} · ${t.daysLeft(7)}`);
    const ok = card.querySelector('[data-status="ok"]') as HTMLElement;
    expect(ok.textContent).toContain(t.stock.lots.noLotNo);
    expect(ok.textContent).not.toContain(t.lotStatus.ok);
    // Ảnh nhỏ từ máy chính; không cần quyền giá vốn: không gọi API giá / phiếu nhập.
    expect((within(card).getByRole('img') as HTMLImageElement).src).toBe(
      'http://10.0.0.5:47615/api/v1/images/img1?size=thumb',
    );
    expect(calls.every((c) => c.method === 'GET')).toBe(true);

    // Sự kiện tồn kho (stock.changed làm mới `stock-lots`) → tồn mới.
    api({ 'GET /api/v1/stock/p1/lots': () => json(200, [{ ...COCA_LOTS[1]!, qty_milli: 1000 }]) });
    await act(() => clients.qc!.invalidateQueries({ queryKey: ['stock-lots'] }));
    await vi.waitFor(() => expect(card.querySelector('[data-stock]')?.textContent).toBe('1 chai'));
  });

  it('LookupPage: hàng ngừng kinh doanh có nhãn; mã lạ / mã cân → báo lỗi trên trang, bỏ thẻ cũ', async () => {
    api();
    renderMobile('/lookup');
    scan('8930000000002');
    const card = await screen.findByRole('region', { name: 'Gạo ST25' });
    expect(within(card).getByText(l.inactive)).toBeTruthy();
    expect(within(card).getByText(l.noStock)).toBeTruthy();

    scan('1111111111111');
    expect((await screen.findByRole('alert')).textContent).toBe(l.notFound('1111111111111'));
    // Không để thẻ (và giá) của hàng trước dưới mã vừa quét.
    expect(screen.queryByRole('region', { name: 'Gạo ST25' })).toBeNull();
    expect(scanFeedback).toHaveBeenCalledWith('error');

    scan('8930000000002');
    await screen.findByRole('region', { name: 'Gạo ST25' });
    expect(screen.queryByRole('alert')).toBeNull();
    scan('2000123004500');
    expect((await screen.findByRole('alert')).textContent).toBe(l.scaleCode);
    expect(screen.queryByRole('region', { name: 'Gạo ST25' })).toBeNull();
  });

  it('camera: lỗi tra cứu hiện trong lớp phủ (toast bị ẩn khi quét), thẻ gọn của hàng trước bị bỏ', async () => {
    camera.on = true;
    api();
    renderMobile('/lookup');
    fireEvent.click(await screen.findByRole('button', { name: t.scanner.camera }));
    await vi.waitFor(() => expect(fake.scanning).toBe(true));
    const overlay = () => document.querySelector<HTMLElement>('[data-scan-overlay]')!;

    await act(async () => fake.emit('8934588012345'));
    await vi.waitFor(() => expect(overlay().textContent).toContain('Coca-Cola'));
    await vi.waitFor(() => expect(fake.scanning).toBe(true));

    await act(async () => fake.emit('1111111111111'));
    const flash = await vi.waitFor(() => {
      const el = overlay().querySelector<HTMLElement>('[data-flash="error"]');
      expect(el).not.toBeNull();
      return el!;
    });
    expect(flash.textContent).toBe(l.notFound('1111111111111'));
    expect(overlay().textContent).not.toContain('Coca-Cola');
    expect(overlay().textContent).not.toContain('230.000đ');
  });
});
