import type { Invoice, InvoiceLine } from './returnModel';

/** Dữ liệu mẫu cho test các trang hoá đơn / trả hàng. */
export function json(status: number, body: unknown): Response {
  return new Response(status === 204 ? null : JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

export function invoiceLine(over: Partial<InvoiceLine> = {}): InvoiceLine {
  return {
    id: 'l1',
    product_id: 'p1',
    product_name: 'Coca lon',
    sku: 'SP000001',
    unit_id: 'u1',
    unit_name: 'lon',
    factor_milli: 1000,
    qty_milli: 3000,
    base_qty_milli: 3000,
    list_price: 10000,
    unit_price: 10000,
    discount: 0,
    line_total: 30000,
    alloc_discount: 0,
    net_total: 30000,
    returned_qty_milli: 0,
    returned_amount: 0,
    scale_code: null,
    lots: [{ lot_id: null, qty_milli_base: 3000 }],
    ...over,
  };
}

export function invoice(over: Partial<Invoice> = {}): Invoice {
  return {
    id: 'i1',
    code: 'HD000001',
    status: 'completed',
    created_at: '2026-11-28T03:00:00.000Z',
    device_id: 'd1',
    shift_id: 'sh1',
    cashier_id: 'u1',
    cashier_name: 'Thu ngân A',
    customer_id: 'c1',
    customer_name: 'Chị Lan',
    customer_phone: '0901234567',
    note: '',
    subtotal: 30000,
    discount: 0,
    total: 30000,
    paid_cash: 50000,
    paid_transfer: 0,
    change_amount: 20000,
    debt_amount: 0,
    active_return_count: 0,
    replayed: false,
    lines: [invoiceLine()],
    ...over,
  };
}
