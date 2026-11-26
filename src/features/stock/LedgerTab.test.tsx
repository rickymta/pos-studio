import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactNode } from 'react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import type { Product } from '@/features/catalog/productModel';
import { ApiProvider } from '@/lib/api/hooks';
import { vi as t } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { LedgerTab } from './LedgerTab';
import { LotsTab } from './LotsTab';

const product = { id: 'p1', name: 'Sữa tươi', base_unit: 'hộp', track_lot: true } as Product;

function json(body: unknown) {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { 'Content-Type': 'application/json' },
  });
}

const entry = (id: string, extra: Record<string, unknown>) => ({
  id,
  created_at: '2026-11-26T08:00:00.000Z',
  kind: 'purchase',
  ref_type: null,
  ref_id: null,
  ref_code: null,
  lot_no: 'L01',
  expiry_date: '2027-01-31',
  qty_delta_milli: 24000,
  balance_after_milli: 24000,
  value_delta: 240000,
  ...extra,
});

function setup() {
  const cursors: (string | null)[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL) => {
      const url = new URL(String(input));
      if (url.pathname === '/api/v1/stock/p1/ledger') {
        const cursor = url.searchParams.get('cursor');
        cursors.push(cursor);
        return Promise.resolve(
          cursor === null
            ? json({
                items: [
                  entry('e2', {
                    kind: 'stocktake_adjust',
                    ref_type: 'stocktake',
                    ref_id: 'st1',
                    ref_code: 'KK000001',
                    qty_delta_milli: -2000,
                    balance_after_milli: 22000,
                    value_delta: -20000,
                  }),
                ],
                next_cursor: 'c1',
              })
            : json({
                items: [
                  entry('e1', { ref_type: 'purchase_order', ref_id: 'po1', ref_code: 'PN000001' }),
                ],
                next_cursor: null,
              }),
        );
      }
      if (url.pathname === '/api/v1/stock/p1/lots')
        return Promise.resolve(
          json([
            {
              lot_id: 'lot1',
              lot_no: 'L01',
              expiry_date: '2026-11-21',
              qty_milli: 2000,
              status: 'expired',
              days_left: -5,
            },
            {
              lot_id: 'lot2',
              lot_no: null,
              expiry_date: '2027-03-31',
              qty_milli: 20000,
              status: 'ok',
              days_left: 124,
            },
          ]),
        );
      return Promise.resolve(json({}));
    }),
  );
  return cursors;
}

function renderIn(el: ReactNode, permissions: string[]) {
  useSession.setState({ permissions });
  const router = createMemoryRouter([{ path: '/', element: el }]);
  return render(
    <ApiProvider baseUrl="http://x">
      <RouterProvider router={router} />
    </ApiProvider>,
  );
}

afterEach(() => vi.unstubAllGlobals());

describe('Thẻ kho và tồn theo lô', () => {
  it('thẻ kho: mã chứng từ là link tới phiếu, tải thêm theo cursor, giá trị theo quyền', async () => {
    const cursors = setup();
    renderIn(<LedgerTab product={product} />, ['product.view', 'product.view_cost']);
    const kk = await screen.findByRole('link', { name: 'KK000001' });
    expect(kk.getAttribute('href')).toBe('/stocktakes/st1');
    expect(screen.getByText('-2 hộp')).toBeTruthy();
    expect(screen.getByText('-20.000đ')).toBeTruthy();
    expect(screen.getByText(t.movementKind.stocktake_adjust!)).toBeTruthy();
    await userEvent.setup().click(screen.getByRole('button', { name: t.catalog.common.loadMore }));
    const pn = await screen.findByRole('link', { name: 'PN000001' });
    expect(pn.getAttribute('href')).toBe('/purchases/po1');
    expect(cursors).toEqual([null, 'c1']);
    expect(screen.queryByRole('button', { name: t.catalog.common.loadMore })).toBeNull();
  });

  it('thẻ kho thiếu product.view_cost: không có cột giá trị', async () => {
    setup();
    renderIn(<LedgerTab product={product} />, ['product.view']);
    await screen.findByText('KK000001');
    expect(screen.queryByRole('columnheader', { name: t.stock.ledger.value })).toBeNull();
  });

  it('tồn theo lô: tình trạng hạn dùng và tổng tồn', async () => {
    setup();
    renderIn(<LotsTab product={product} />, ['product.view']);
    const expired = (await screen.findByText('L01')).closest('tr')!;
    expect(expired.getAttribute('data-status')).toBe('expired');
    expect(expired.textContent).toContain(t.daysLeft(-5));
    expect(screen.getByText(t.stock.lots.noLotNo)).toBeTruthy();
    await waitFor(() => expect(screen.getByText('22 hộp')).toBeTruthy());
  });
});
