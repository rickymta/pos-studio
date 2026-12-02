import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { json } from '@/features/sales/sales.fixtures';
import { ApiProvider } from '@/lib/api/hooks';
import type { PrinterConfig } from '@/lib/native';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { PrinterSettingsSection } from './PrinterSettingsSection';

const tauri = vi.hoisted(() => ({
  isTauri: vi.fn(() => false),
  invoke: vi.fn(),
}));
vi.mock('@tauri-apps/api/core', () => tauri);

const p = t.storeSettings.printer;

const NONE: PrinterConfig = {
  kind: 'none',
  address: '',
  system_name: '',
  paper: 'mm80',
  copies: 1,
  auto_print: false,
  open_drawer: false,
};

interface Call {
  method: string;
  path: string;
  body?: unknown;
}

function fakeApi() {
  const calls: Call[] = [];
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : undefined;
    calls.push({ method, path: url.pathname, body });
    if (url.pathname === '/api/v1/settings/printer' && method === 'PUT') {
      const b = body as PrinterConfig;
      // Máy chính chuẩn hoá địa chỉ (thêm cổng 9100).
      return Promise.resolve(
        json(200, { ...b, address: b.address.includes(':') ? b.address : `${b.address}:9100` }),
      );
    }
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
  return calls;
}

function renderSection(initial: PrinterConfig = NONE) {
  useSession.setState({ permissions: ['system.settings'] });
  render(
    <ApiProvider baseUrl="http://x">
      <PrinterSettingsSection
        initial={initial}
        store={{ store_id: 's1', name: 'Tạp hoá An', address: 'Q1', phone: '0909' }}
        receipt={{
          footer: 'Cảm ơn quý khách',
          show_barcode: true,
          show_transfer_qr: false,
          show_logo: true,
        }}
      />
    </ApiProvider>,
  );
  return screen.getByRole('form', { name: p.title });
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useToasts.setState({ items: [] });
  tauri.isTauri.mockReset();
  tauri.isTauri.mockReturnValue(false);
  tauri.invoke.mockReset();
  tauri.invoke.mockResolvedValue(undefined);
});
afterEach(() => vi.unstubAllGlobals());

describe('PrinterSettingsSection', () => {
  it('PrinterSettingsSection: ngoài Tauri hiện thông báo; mock Tauri: In thử gọi print_test với config đang nhập', async () => {
    const calls = fakeApi();
    const form = renderSection();
    expect(within(form).getByRole('note').textContent).toBe(p.onlyDesktop);
    const user = userEvent.setup();
    await user.selectOptions(within(form).getByLabelText(p.kind), 'network');
    expect((within(form).getByRole('button', { name: p.test }) as HTMLButtonElement).disabled).toBe(
      true,
    );
    // Lưu vẫn được (cấu hình nằm ở máy chính); thiếu địa chỉ thì báo trên ô.
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    expect(within(form).getByRole('alert').textContent).toBe(p.errors.address);
    await user.type(within(form).getByLabelText(p.address, { exact: false }), '192.168.1.50');
    await user.click(within(form).getByRole('checkbox', { name: p.autoPrint }));
    await user.click(within(form).getByRole('button', { name: t.common.save }));
    await waitFor(() => expect(calls.some((c) => c.method === 'PUT')).toBe(true));
    expect(calls.find((c) => c.method === 'PUT')!.body).toEqual({
      ...NONE,
      kind: 'network',
      address: '192.168.1.50',
      auto_print: true,
    });
    // Địa chỉ đã chuẩn hoá từ máy chính hiện lại trên ô.
    await waitFor(() =>
      expect(
        (within(form).getByLabelText(p.address, { exact: false }) as HTMLInputElement).value,
      ).toBe('192.168.1.50:9100'),
    );
    expect(tauri.invoke).not.toHaveBeenCalled();
  });

  it('mock Tauri: In thử gọi print_test với config đang nhập (chưa lưu); lỗi máy in hiện toast', async () => {
    tauri.isTauri.mockReturnValue(true);
    fakeApi();
    const form = renderSection({ ...NONE, kind: 'network', address: '10.0.0.9:9100' });
    expect(within(form).queryByRole('note')).toBeNull();
    const user = userEvent.setup();
    await user.selectOptions(within(form).getByLabelText(p.paper), 'mm58');
    await user.selectOptions(within(form).getByLabelText(p.copies), '2');
    await user.click(within(form).getByRole('button', { name: p.test }));
    await waitFor(() =>
      expect(tauri.invoke).toHaveBeenCalledWith('print_test', {
        config: { ...NONE, kind: 'network', address: '10.0.0.9:9100', paper: 'mm58', copies: 2 },
      }),
    );
    expect(useToasts.getState().items.map((i) => i.message)).toContain(p.tested);

    tauri.invoke.mockRejectedValueOnce('PRINTER_UNREACHABLE');
    await user.click(within(form).getByRole('button', { name: p.drawer }));
    await waitFor(() =>
      expect(useToasts.getState().items.map((i) => i.message)).toContain(
        t.print.errors.PRINTER_UNREACHABLE,
      ),
    );
    expect(tauri.invoke).toHaveBeenLastCalledWith('open_cash_drawer', {
      config: expect.objectContaining({ kind: 'network' }) as unknown,
    });
  });

  it('mock Tauri: máy in hệ thống chọn từ list_printers; Xem trước hiện ảnh receipt_preview', async () => {
    tauri.isTauri.mockReturnValue(true);
    tauri.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'list_printers') return Promise.resolve(['XP-80C', 'Microsoft Print to PDF']);
      if (cmd === 'receipt_preview') return Promise.resolve('iVBORw0KGgo=');
      return Promise.resolve(undefined);
    });
    fakeApi();
    const form = renderSection();
    const user = userEvent.setup();
    await user.selectOptions(within(form).getByLabelText(p.kind), 'system');
    const select = await within(form).findByRole('combobox', { name: p.systemName });
    await waitFor(() =>
      expect([...(select as HTMLSelectElement).options].map((o) => o.value)).toEqual([
        '',
        'XP-80C',
        'Microsoft Print to PDF',
      ]),
    );
    await user.selectOptions(select, 'XP-80C');
    await user.click(within(form).getByRole('button', { name: p.preview }));
    const img = await within(form).findByRole('img', { name: p.previewAlt });
    expect(img.getAttribute('src')).toBe('data:image/png;base64,iVBORw0KGgo=');
    const call = tauri.invoke.mock.calls.find((c) => c[0] === 'receipt_preview')!;
    const args = call[1] as { receipt: { store_name: string; footer: string }; paper: string };
    expect(args.paper).toBe('mm80');
    expect(args.receipt.store_name).toBe('Tạp hoá An');
    expect(args.receipt.footer).toBe('Cảm ơn quý khách');
  });
});
