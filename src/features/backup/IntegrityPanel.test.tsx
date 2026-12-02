import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { json, loginAs, stubApi } from '@/test/mobile';
import { IntegrityPanel } from './IntegrityPanel';

const b = t.backup;

function report(ok: boolean) {
  return {
    checked_at: '2026-12-02T03:00:00Z',
    duration_ms: 42,
    quick: false,
    ok,
    sqlite: ['ok'],
    foreign_keys: { total: 0, samples: [] },
    stock: ok
      ? []
      : [
          {
            product_id: 'p1',
            sku: 'SP000001',
            name: 'Mì Hảo Hảo',
            lot_id: null,
            lot_no: null,
            expected_qty_milli: 10_000,
            actual_qty_milli: 12_000,
          },
        ],
    customer_debt: [],
    supplier_debt: [],
    search_index: null,
    sequences: [],
  };
}

beforeEach(() => useSession.setState(useSession.getInitialState(), true));
afterEach(() => vi.unstubAllGlobals());

describe('IntegrityPanel', () => {
  it('hiện dòng lệch tồn kho kèm tên hàng; Dựng lại số dư hỏi xác nhận, gọi repair rồi kiểm lại', async () => {
    loginAs(['system.backup'], 'Chủ', 'Chủ cửa hàng');
    let repaired = false;
    const calls = stubApi((c) => {
      if (c.method === 'GET' && c.path === '/api/v1/integrity') return json(200, report(repaired));
      if (c.method === 'POST' && c.path === '/api/v1/integrity/repair') {
        repaired = true;
        return json(200, {
          stock_rows: 1,
          cost_rows: 0,
          customers: 0,
          suppliers: 0,
          search_rebuilt: false,
          sequences: [],
        });
      }
      return undefined;
    });
    render(
      <ApiProvider baseUrl="http://127.0.0.1:47615" mode="main">
        <IntegrityPanel />
      </ApiProvider>,
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: b.fullCheck }));
    expect(await screen.findByText('Mì Hảo Hảo')).toBeTruthy();
    expect(calls.find((c) => c.path === '/api/v1/integrity')?.query.get('quick')).toBe('false');
    expect(screen.getByText(b.items.stock).className).toContain('red');
    expect(screen.queryByText(b.allOk)).toBeNull();

    await user.click(screen.getByRole('button', { name: b.repair }));
    const confirm = await screen.findByRole('alertdialog', { name: b.repairTitle });
    expect(calls.some((c) => c.path === '/api/v1/integrity/repair')).toBe(false);
    await user.click(within(confirm).getByRole('button', { name: b.repair }));

    expect(await screen.findByText(b.allOk)).toBeTruthy();
    await waitFor(() => expect(screen.queryByText('Mì Hảo Hảo')).toBeNull());
    const checks = calls.filter((c) => c.path === '/api/v1/integrity');
    expect(checks).toHaveLength(2);
    // Kiểm lại cùng loại (đầy đủ).
    expect(checks[1]!.query.get('quick')).toBe('false');
    expect(screen.queryByRole('button', { name: b.repair })).toBeNull();
  });
});
