import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { useSession } from '@/stores/session';
import { ProductPicker } from './ProductPicker';

function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const item = (id: string, name: string) => ({
  id,
  sku: id.toUpperCase(),
  name,
  base_unit: 'lon',
  default_sale_unit_name: 'lon',
  default_sale_price: 10000,
  primary_image_id: null,
  active: true,
});

function fakeApi() {
  const calls: string[] = [];
  const f = vi.fn((input: RequestInfo | URL) => {
    const url = new URL(String(input));
    calls.push(url.pathname + url.search);
    if (url.pathname === '/api/v1/products')
      return Promise.resolve(
        json(200, { items: [item('p1', 'Coca lon'), item('p2', 'Coca chai')], next_cursor: null }),
      );
    if (url.pathname === '/api/v1/barcodes/8935049500469')
      return Promise.resolve(
        json(200, {
          product_id: 'p1',
          product_name: 'Coca lon',
          unit_id: 'u2',
          unit_name: 'thùng',
          factor_milli: 24000,
          sale_price: 220000,
        }),
      );
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return calls;
}

/** Máy quét: chuỗi phím liên tiếp rất nhanh rồi Enter, gửi thẳng lên `window`. */
function scan(code: string) {
  for (const key of [...code, 'Enter']) {
    window.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
  }
}

function renderPicker(props: Partial<Parameters<typeof ProductPicker>[0]> = {}) {
  const onPick = vi.fn();
  render(
    <ApiProvider baseUrl="http://x">
      <ProductPicker mode="purchase" onPick={onPick} {...props} />
    </ApiProvider>,
  );
  return onPick;
}

beforeEach(() => useSession.setState({ permissions: ['product.view'] }));
afterEach(() => vi.unstubAllGlobals());

describe('ProductPicker', () => {
  it('↑↓ Enter chọn gợi ý', async () => {
    const calls = fakeApi();
    const onPick = renderPicker();
    const user = userEvent.setup();
    const input = screen.getByRole('combobox');
    await user.type(input, 'coca');
    const options = await screen.findAllByRole('option');
    expect(options.map((o) => o.textContent)).toEqual([
      expect.stringContaining('Coca lon'),
      expect.stringContaining('Coca chai'),
    ]);
    // Chỉ gọi tìm kiếm sau khi ngừng gõ (debounce), không gọi theo từng ký tự.
    expect(calls.filter((c) => c.startsWith('/api/v1/products'))).toHaveLength(1);
    expect(calls[0]).toContain('q=coca');
    expect(options[0]!.getAttribute('aria-selected')).toBe('true');

    await user.keyboard('{ArrowDown}');
    expect(screen.getAllByRole('option')[1]!.getAttribute('aria-selected')).toBe('true');
    await user.keyboard('{ArrowDown}'); // dừng ở dòng cuối
    await user.keyboard('{ArrowUp}{ArrowDown}');
    await user.keyboard('{Enter}');
    expect(onPick).toHaveBeenCalledWith({ product_id: 'p2' });
    expect((input as HTMLInputElement).value).toBe('');
    expect(screen.queryByRole('option')).toBeNull();
  });

  it('quét mã gọi onPick theo mã vạch', async () => {
    fakeApi();
    const onPick = renderPicker();
    scan('8935049500469');
    await waitFor(() => expect(onPick).toHaveBeenCalledWith({ product_id: 'p1', unit_id: 'u2' }));
  });

  it('gõ tay mã vạch rồi Enter: tra mã để lấy đúng đơn vị của mã', async () => {
    fakeApi();
    const onPick = renderPicker();
    const user = userEvent.setup();
    await user.type(screen.getByRole('combobox'), '8935049500469');
    await screen.findAllByRole('option');
    await user.keyboard('{Enter}');
    await waitFor(() => expect(onPick).toHaveBeenCalledWith({ product_id: 'p1', unit_id: 'u2' }));
    expect(onPick).toHaveBeenCalledTimes(1);
  });

  it('gõ tay mã vạch có onScan: chuyển mã cho nơi gọi', async () => {
    fakeApi();
    const onScan = vi.fn();
    const onPick = renderPicker({ onScan });
    const user = userEvent.setup();
    await user.type(screen.getByRole('combobox'), '8935049500469{Enter}');
    await waitFor(() => expect(onScan).toHaveBeenCalledWith('8935049500469'));
    expect(onPick).not.toHaveBeenCalled();
  });

  it('chuỗi toàn số không phải mã vạch: Enter chọn gợi ý', async () => {
    fakeApi();
    const onPick = renderPicker();
    const user = userEvent.setup();
    await user.type(screen.getByRole('combobox'), '12345678');
    await screen.findAllByRole('option');
    await user.keyboard('{Enter}');
    await waitFor(() => expect(onPick).toHaveBeenCalledWith({ product_id: 'p1' }));
  });

  it('có onScan thì chuyển mã quét cho nơi gọi, không tự tra mã', async () => {
    const calls = fakeApi();
    const onScan = vi.fn();
    const onPick = renderPicker({ onScan });
    scan('8935049500469');
    await waitFor(() => expect(onScan).toHaveBeenCalledWith('8935049500469'));
    expect(onPick).not.toHaveBeenCalled();
    expect(calls.some((c) => c.startsWith('/api/v1/barcodes'))).toBe(false);
  });

  it('mode sale: Enter trên mã gõ tay chuyển thẳng cho onScan; mã không có thì chọn gợi ý', async () => {
    const calls = fakeApi();
    const onScan = vi.fn((code: string) => Promise.resolve(code === '2000123012345'));
    const onPick = renderPicker({ mode: 'sale', onScan });
    const user = userEvent.setup();
    // Mã cân: không có trong bảng mã vạch nhưng nơi gọi tra được.
    await user.type(screen.getByRole('combobox'), '2000123012345{Enter}');
    await waitFor(() => expect(onScan).toHaveBeenCalledWith('2000123012345'));
    expect(onPick).not.toHaveBeenCalled();
    expect(calls.some((c) => c.startsWith('/api/v1/barcodes'))).toBe(false);

    await user.type(screen.getByRole('combobox'), '12345678');
    await screen.findAllByRole('option');
    await user.keyboard('{Enter}');
    await waitFor(() => expect(onPick).toHaveBeenCalledWith({ product_id: 'p1' }));
  });
});
