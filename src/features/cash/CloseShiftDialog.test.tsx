import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { json } from '@/features/sales/sales.fixtures';
import { ApiProvider } from '@/lib/api/hooks';
import type { PrinterConfig, ShiftSummary } from '@/lib/native';
import { useToasts } from '@/lib/toast';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import type { Shift } from './cashModel';
import { CloseShiftDialog } from './CloseShiftDialog';

const tauri = vi.hoisted(() => ({
  isTauri: vi.fn(() => true),
  invoke: vi.fn(),
}));
vi.mock('@tauri-apps/api/core', () => tauri);

const d = t.cash.closeDialog;
const p = t.cash.print;

const OPEN: Shift = {
  id: 'sh1',
  device_id: 'dev1',
  device_name: 'Quầy 1',
  opened_at: '2026-11-28T01:00:00.000Z',
  opened_by: 'u1',
  opened_by_name: 'Thu ngân A',
  opening_cash: 500000,
  handed_to_store_fund: 0,
  note: '',
  closed_at: null,
  counted_cash: null,
  expected_cash: null,
  diff: null,
  totals: {
    cash_receipts: 200000,
    cash_payments: 50000,
    transfer_receipts: 0,
    transfer_payments: 0,
    expected_cash: 650000,
    invoice_count: 3,
  },
};

const CLOSED: Shift = {
  ...OPEN,
  closed_at: '2026-11-28T10:00:00.000Z',
  counted_cash: 640000,
  expected_cash: 650000,
  diff: -10000,
  handed_to_store_fund: 600000,
};

const SUMMARY: ShiftSummary = {
  shift: CLOSED,
  sales: {
    invoice_count: 3,
    gross: 200000,
    discount: 0,
    sales: 200000,
    return_count: 0,
    returns: 0,
    net: 200000,
  },
  payments: {
    cash: 200000,
    transfer: 0,
    debt: 0,
    refund_cash: 0,
    refund_transfer: 0,
    refund_debt: 0,
  },
  cash_lines: [],
  store_name: 'Tạp hoá An',
  store_address: '',
  store_phone: '',
};

const PRINTER: PrinterConfig = {
  kind: 'network',
  address: '192.168.1.50:9100',
  system_name: '',
  paper: 'mm80',
  copies: 2,
  auto_print: true,
  open_drawer: true,
};

function fakeApi(printer: PrinterConfig) {
  const f = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? 'GET';
    const path = url.pathname;
    if (path === '/api/v1/shifts/sh1/close' && method === 'POST')
      return Promise.resolve(json(200, CLOSED));
    if (path === '/api/v1/shifts/sh1/summary') return Promise.resolve(json(200, SUMMARY));
    if (path === '/api/v1/settings/printer') return Promise.resolve(json(200, printer));
    return Promise.resolve(json(404, { code: 'NOT_FOUND', message: 'Không tìm thấy' }));
  });
  vi.stubGlobal('fetch', f);
}

async function closeShift() {
  useSession.setState({ permissions: ['cash.shift'] });
  const onClose = vi.fn();
  render(
    <ApiProvider baseUrl="http://x">
      <CloseShiftDialog shift={OPEN} onClose={onClose} />
    </ApiProvider>,
  );
  const user = userEvent.setup();
  const dialog = await screen.findByRole('dialog', { name: d.title });
  await user.type(within(dialog).getByLabelText(d.counted), '640000');
  await user.type(within(dialog).getByLabelText(d.handed), '600000');
  await user.click(within(dialog).getByRole('button', { name: d.submit }));
  const done = await screen.findByRole('dialog', { name: d.doneTitle });
  expect(within(done).getByTestId('closed-diff').textContent).toBe('-10.000đ');
  return { user, done, onClose };
}

beforeEach(() => {
  useSession.setState(useSession.getInitialState(), true);
  useToasts.setState({ items: [] });
  tauri.isTauri.mockReset();
  tauri.isTauri.mockReturnValue(true);
  tauri.invoke.mockReset();
  tauri.invoke.mockResolvedValue(undefined);
});
afterEach(() => vi.unstubAllGlobals());

describe('CloseShiftDialog', () => {
  it('chốt ca xong: In phiếu chốt ca gọi print_shift_close với summary và cấu hình máy in', async () => {
    fakeApi(PRINTER);
    const { user, done, onClose } = await closeShift();
    await user.click(within(done).getByRole('button', { name: p.thermal }));
    await waitFor(() =>
      expect(tauri.invoke).toHaveBeenCalledWith('print_shift_close', {
        summary: SUMMARY,
        config: PRINTER,
      }),
    );
    await waitFor(() =>
      expect(useToasts.getState().items.map((i) => i.message)).toContain(p.printed),
    );
    // Hộp vẫn mở tới khi bấm Đóng.
    expect(onClose).not.toHaveBeenCalled();
    // Nút Đóng ở chân hộp (nút X ở tiêu đề cũng tên Đóng).
    await user.click(within(done).getAllByRole('button', { name: d.close }).at(-1)!);
    expect(onClose).toHaveBeenCalled();
  });

  it('chưa chọn máy in → thông báo kèm nút In A4 (in qua hộp thoại của hệ điều hành)', async () => {
    fakeApi({ ...PRINTER, kind: 'none', address: '' });
    const { user, done } = await closeShift();
    await user.click(within(done).getByRole('button', { name: p.thermal }));
    await waitFor(() =>
      expect(useToasts.getState().items.find((i) => i.message === p.noPrinter)).toBeTruthy(),
    );
    expect(tauri.invoke).not.toHaveBeenCalledWith('print_shift_close', expect.anything());
    const item = useToasts.getState().items.find((i) => i.message === p.noPrinter)!;
    expect(item.kind).toBe('error');
    expect(item.action?.label).toBe(p.a4);

    item.action!.onClick();
    await waitFor(() => expect(tauri.invoke).toHaveBeenCalledWith('print_page'));
    expect(
      within(document.getElementById('print-root')!).getByTestId('shift-close-sheet'),
    ).toBeTruthy();
  });
});
