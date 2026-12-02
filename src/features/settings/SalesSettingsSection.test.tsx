import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { json } from '@/features/sales/sales.fixtures';
import { ApiProvider } from '@/lib/api/hooks';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { SalesSettingsSection } from './SalesSettingsSection';
import { ean13CheckDigit } from './salesSettingsModel';
import type { SalesSettings } from './salesSettingsModel';

const s = t.storeSettings.sales;

const DEFAULTS: SalesSettings = {
  allow_sell_beyond_stock: true,
  scale: {
    enabled: true,
    prefixes: ['20', '21', '22', '23', '24', '25', '26', '27', '28'],
    plu_len: 5,
    value_kind: 'weight',
    value_decimals: 3,
  },
  internal_prefix: '29',
  vietqr: null,
  receipt: { footer: '', show_barcode: true, show_transfer_qr: false, show_logo: true },
};

interface Call {
  method: string;
  path: string;
  query: Record<string, string>;
  body?: unknown;
}

function fakeApi(opts: { putError?: unknown } = {}) {
  const calls: Call[] = [];
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
    calls.push({ method, path: url.pathname, query: Object.fromEntries(url.searchParams), body });
    if (url.pathname === '/api/v1/settings/sales' && method === 'PUT')
      return Promise.resolve(opts.putError ? json(400, opts.putError) : json(200, body));
    if (url.pathname === '/api/v1/sales/lookup')
      return Promise.resolve(
        json(200, {
          product_id: 'p1',
          name: 'Thịt heo ba chỉ',
          base_unit: 'kg',
          scale: { code: url.searchParams.get('code'), qty_milli: 1234 },
          unit: { name: 'kg' },
        }),
      );
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return calls;
}

function renderSection(initial: SalesSettings = DEFAULTS, permissions = ['system.settings']) {
  useSession.setState({ permissions });
  render(
    <ApiProvider baseUrl="http://x">
      <SalesSettingsSection initial={initial} />
    </ApiProvider>,
  );
  return screen.getByRole('form', { name: s.title });
}

/** Mã cân `20` + PLU + giá trị + số kiểm tra đúng. */
function scaleCode(first12: string): string {
  return first12 + String(ean13CheckDigit(first12));
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useToasts.setState({ items: [] });
});
afterEach(() => vi.unstubAllGlobals());

describe('SalesSettingsSection', () => {
  it('SalesSettingsSection: PLU 7 báo lỗi trên ô; chọn Vietcombank điền 970436; Lưu gửi PUT /settings/sales', async () => {
    const calls = fakeApi();
    const form = renderSection();
    const user = userEvent.setup();
    const plu = within(form).getByLabelText(s.scale.pluLen);
    await user.clear(plu);
    await user.type(plu, '7');
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    expect(within(form).getByRole('alert').textContent).toBe(s.scale.errors.pluLen);
    expect(plu.className).toContain('border-red-500');
    expect(calls.some((c) => c.method === 'PUT')).toBe(false);

    await user.clear(plu);
    await user.type(plu, '6');
    await user.selectOptions(within(form).getByLabelText(s.vietqr.bank), 'Vietcombank');
    expect((within(form).getByLabelText(s.vietqr.bin) as HTMLInputElement).value).toBe('970436');
    await user.type(within(form).getByLabelText(s.vietqr.accountNo), '0071000123456');
    await user.type(
      within(form).getByLabelText(s.vietqr.accountName, { exact: false }),
      'Nguyễn Văn Đức',
    );
    await user.tab();
    expect(
      (within(form).getByLabelText(s.vietqr.accountName, { exact: false }) as HTMLInputElement)
        .value,
    ).toBe('NGUYEN VAN DUC');
    await user.click(within(form).getByRole('checkbox', { name: s.receipt.showTransferQr }));
    await user.click(within(form).getByRole('checkbox', { name: s.allowBeyondStock }));
    await user.click(within(form).getByRole('button', { name: t.common.save }));

    await waitFor(() => expect(calls.some((c) => c.method === 'PUT')).toBe(true));
    const put = calls.find((c) => c.method === 'PUT')!;
    expect(put.path).toBe('/api/v1/settings/sales');
    expect(put.body).toEqual({
      allow_sell_beyond_stock: false,
      scale: { ...DEFAULTS.scale, plu_len: 6 },
      internal_prefix: '29',
      vietqr: { bank_bin: '970436', account_no: '0071000123456', account_name: 'NGUYEN VAN DUC' },
      receipt: { footer: '', show_barcode: true, show_transfer_qr: true, show_logo: true },
    });
    expect(useToasts.getState().items.map((i) => i.message)).toContain(s.saved);
  });

  it('VietQR để trống cả ba ô thì gửi vietqr null; BIN lạ chọn "Ngân hàng khác"', async () => {
    const calls = fakeApi();
    const form = renderSection({
      ...DEFAULTS,
      vietqr: { bank_bin: '970999', account_no: '123', account_name: 'AN' },
    });
    const user = userEvent.setup();
    expect((within(form).getByLabelText(s.vietqr.bank) as HTMLSelectElement).value).toBe('other');
    await user.clear(within(form).getByLabelText(s.vietqr.bin));
    await user.clear(within(form).getByLabelText(s.vietqr.accountNo));
    await user.clear(within(form).getByLabelText(s.vietqr.accountName, { exact: false }));
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    await waitFor(() => expect(calls.some((c) => c.method === 'PUT')).toBe(true));
    expect((calls.find((c) => c.method === 'PUT')!.body as SalesSettings).vietqr).toBeNull();
  });

  it('lỗi field của máy chính hiện trên đúng ô', async () => {
    fakeApi({
      putError: {
        code: 'VALIDATION_FAILED',
        message: 'Dữ liệu không hợp lệ',
        details: { field: 'scale.prefixes', reason: 'tiền tố bị lặp' },
      },
    });
    const form = renderSection();
    const user = userEvent.setup();
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    expect((await within(form).findByRole('alert')).textContent).toBe('tiền tố bị lặp');
    expect(within(form).getByLabelText(s.scale.prefixes, { exact: false }).className).toContain(
      'border-red-500',
    );
  });

  it('ô tiền tố mã nội bộ: lỗi scale.prefixes hiện nguyên văn ở ô tiền tố mã cân', async () => {
    const calls = fakeApi({
      putError: {
        code: 'VALIDATION_FAILED',
        message: 'Dữ liệu không hợp lệ',
        details: { field: 'scale.prefixes', reason: 'tiền tố 27 đang dành cho mã nội bộ' },
      },
    });
    const form = renderSection();
    const user = userEvent.setup();
    const internal = within(form).getByLabelText(s.scale.internalPrefix, { exact: false });
    expect((internal as HTMLInputElement).value).toBe('29');
    const prefixes = within(form).getByLabelText(s.scale.prefixes, { exact: false });

    // Kiểm ở máy khách: tiền tố sai dạng báo trên ô mã nội bộ; trùng mã cân báo trên ô mã cân.
    await user.clear(internal);
    await user.type(internal, '19');
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    expect(within(form).getByRole('alert').textContent).toBe(s.scale.errors.internalPrefix);
    expect(internal.className).toContain('border-red-500');
    await user.clear(internal);
    await user.type(internal, '28');
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    expect(within(form).getByRole('alert').textContent).toBe(s.scale.errors.internalOverlap('28'));
    expect(prefixes.className).toContain('border-red-500');
    expect(calls.some((c) => c.method === 'PUT')).toBe(false);

    // Lỗi của máy chính hiện nguyên văn ở ô tiền tố mã cân; DTO gửi đúng tiền tố nội bộ.
    await user.clear(internal);
    await user.type(internal, '27');
    await user.clear(prefixes);
    await user.type(prefixes, '20, 21');
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    expect((await within(form).findByRole('alert')).textContent).toBe(
      'tiền tố 27 đang dành cho mã nội bộ',
    );
    expect(prefixes.className).toContain('border-red-500');
    const put = calls.find((c) => c.method === 'PUT')!;
    expect((put.body as SalesSettings).internal_prefix).toBe('27');
    expect((put.body as SalesSettings).scale.prefixes).toEqual(['20', '21']);
  });

  it('ô thử mã cân đọc theo cài đặt đang nhập; Tra trên máy chính gọi /sales/lookup', async () => {
    const calls = fakeApi();
    const form = renderSection(DEFAULTS, ['system.settings', 'sale.sell']);
    const user = userEvent.setup();
    const box = within(form).getByLabelText(s.scale.test);
    const code = scaleCode('200012301234');
    await user.type(box, code);
    expect(within(form).getByTestId('scale-preview').textContent).toBe(
      s.scale.parsedWeight('00123', '1,234 kg'),
    );
    // Đổi số chữ số thập phân: đọc lại ngay.
    const dec = within(form).getByLabelText(s.scale.decimals);
    await user.clear(dec);
    await user.type(dec, '2');
    expect(within(form).getByTestId('scale-preview').textContent).toBe(
      s.scale.parsedWeight('00123', '12,34 kg'),
    );

    await user.click(within(form).getByRole('button', { name: s.scale.lookup }));
    expect(
      await within(form).findByText(s.scale.found('Thịt heo ba chỉ', '1,234 kg')),
    ).toBeTruthy();
    expect(calls.find((c) => c.path === '/api/v1/sales/lookup')?.query).toEqual({ code });

    await user.clear(box);
    await user.type(box, code.slice(0, 12) + String((Number(code[12]) + 1) % 10));
    expect(within(form).getByTestId('scale-preview').textContent).toBe(s.scale.badCheck);
    await user.clear(box);
    await user.type(box, '8930000000017');
    expect(within(form).getByTestId('scale-preview').textContent).toBe(s.scale.notScale);
  });
});
