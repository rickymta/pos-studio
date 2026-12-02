import openapi from '../../../contract/openapi.json';
import {
  EVENT_KINDS,
  LOCAL_QUERY_KEYS,
  PASSIVE_KEYS,
  keysForEvent,
  refreshedKeys,
} from './eventMap';
import type { EventKind } from './events';
import { INVENTORY_KEYS, SALES_KEYS } from './invalidate';

function ev(kind: EventKind, ids: string[] = [], truncated = false) {
  return { kind, ids, seq: 1, at: '2026-11-28T00:00:00Z', truncated };
}

/** Mọi query key dạng `queryKey: ['xxx'` trong mã nguồn giao diện. */
function sourceQueryKeys(): Set<string> {
  const files = import.meta.glob<string>(['/src/**/*.{ts,tsx}', '!/src/**/*.test.{ts,tsx}'], {
    query: '?raw',
    import: 'default',
    eager: true,
  });
  const keys = new Set<string>();
  for (const text of Object.values(files)) {
    for (const m of text.matchAll(/queryKey:\s*\[\s*'([a-z][a-z-]*)'/g)) keys.add(m[1]!);
  }
  return keys;
}

describe('eventMap', () => {
  it('keysForEvent: stock.changed gồm stock, stock-lots, product-picker; settings.changed printer.x gồm printer-config', () => {
    const stock = keysForEvent(ev('stock.changed', ['p1']));
    expect(stock).toEqual(expect.arrayContaining(['stock', 'stock-lots', 'product-picker']));
    const printer = keysForEvent(ev('settings.changed', ['printer.dev-1']));
    expect(printer).toEqual(expect.arrayContaining(['printer-config', 'sales-settings']));
    expect(keysForEvent(ev('settings.changed', ['sales']))).not.toContain('printer-config');
  });

  it('resync và sự kiện truncated → làm mới toàn bộ; tin điều khiển không làm gì', () => {
    expect(keysForEvent(ev('resync'))).toBe('all');
    expect(keysForEvent(ev('product.changed', [], true))).toBe('all');
    for (const k of [
      'heartbeat',
      'ready',
      'error',
      'server.shutdown',
      'server.restarted',
      'session.revoked',
      'device.revoked',
    ] as const) {
      expect(keysForEvent(ev(k))).toEqual([]);
    }
  });

  it('mọi EventKind trong hợp đồng đều có trong bảng sự kiện', () => {
    const contractKinds = (
      openapi as unknown as { components: { schemas: { EventKindDto: { enum: string[] } } } }
    ).components.schemas.EventKindDto.enum;
    expect([...EVENT_KINDS].sort()).toEqual([...contractKinds].sort());
  });

  it('mọi key trong INVENTORY_KEYS và SALES_KEYS đều có ít nhất một sự kiện làm mới', () => {
    const refreshed = refreshedKeys();
    for (const k of [...INVENTORY_KEYS, ...SALES_KEYS]) expect(refreshed, k).toContain(k);
  });

  it('mọi query key trong mã nguồn đều được một sự kiện làm mới hoặc là dữ liệu cục bộ', () => {
    const refreshed = refreshedKeys();
    const keys = sourceQueryKeys();
    expect(keys.size).toBeGreaterThan(20);
    const missing = [...keys].filter((k) => !refreshed.has(k) && !LOCAL_QUERY_KEYS.includes(k));
    expect(missing).toEqual([]);
  });

  it('refreshedKeys có overview và report; invoice.changed → overview làm mới, report chỉ stale (RF8)', () => {
    const refreshed = refreshedKeys();
    expect(refreshed).toContain('overview');
    expect(refreshed).toContain('report');
    expect(keysForEvent(ev('invoice.changed'))).toEqual(
      expect.arrayContaining(['overview', 'report']),
    );
    for (const k of [
      'sale_return.changed',
      'stock.changed',
      'shift.changed',
      'cash.changed',
    ] as const)
      expect(keysForEvent(ev(k)), k).toEqual(expect.arrayContaining(['overview', 'report']));
    expect(keysForEvent(ev('product.changed'))).toContain('overview');
    for (const k of [
      'purchase.changed',
      'stocktake.changed',
      'customer.changed',
      'supplier.changed',
      // Báo cáo hiện tên danh mục / thu ngân / thiết bị.
      'catalog.changed',
      'user.changed',
      'device.changed',
    ] as const)
      expect(keysForEvent(ev(k)), k).toContain('report');
    expect(PASSIVE_KEYS).toEqual(['report']);
    expect(SALES_KEYS).toEqual(expect.arrayContaining(['overview', 'report']));
    expect(INVENTORY_KEYS).toEqual(expect.arrayContaining(['overview', 'report']));
  });
});
