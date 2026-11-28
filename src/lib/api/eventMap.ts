// Sự kiện của máy chính → query key TanStack cần làm mới. Sự kiện không mang dữ liệu (spec 8):
// màn hình tự gọi lại API theo quyền của mình. Làm mới theo cả loại (không lọc theo id).
import type { EventKind, ServerEvent } from './events';

// `label-items`: dữ liệu tem (tên, giá, mã vạch của đơn vị).
const PRODUCT = ['products', 'product', 'product-picker', 'barcode', 'label-items'];
const SETTINGS = ['sales-settings', 'inventory-settings', 'store-settings', 'vietqr', 'health'];

/**
 * Bảng đủ mọi `EventKind` (thiếu kind là lỗi kiểu): `'all'` là làm mới toàn bộ; `[]` là tin
 * điều khiển, `EventsBridge` tự xử lý (`server.shutdown`, `session.revoked`, `device.revoked`)
 * hoặc bỏ qua (`ready`, `heartbeat`, `error`).
 */
const KIND_KEYS: Record<EventKind, readonly string[] | 'all'> = {
  'product.changed': [...PRODUCT, 'stock'],
  'price.changed': PRODUCT,
  'stock.changed': ['stock', 'stock-lots', 'stock-ledger', ...PRODUCT],
  'catalog.changed': ['industries', 'categories', 'products'],
  'supplier.changed': ['suppliers', 'supplier-debt'],
  'purchase.changed': ['purchases', 'purchase', 'purchase-returns', 'purchase-return'],
  'stocktake.changed': ['stocktakes', 'stocktake'],
  'invoice.changed': ['invoices', 'invoice', 'shift-current', 'shift'],
  'sale_return.changed': ['sale-returns', 'sale-return', 'invoice'],
  'customer.changed': ['customers', 'customer', 'customer-debt'],
  'shift.changed': ['shifts', 'shift', 'shift-current'],
  'cash.changed': ['cash-book', 'shift-current', 'shift'],
  'settings.changed': SETTINGS,
  'user.changed': ['users', 'roles', 'me'],
  // Tên thiết bị nằm cả trong `/auth/me`.
  'device.changed': ['devices', 'me'],
  'device.revoked': [],
  heartbeat: [],
  resync: 'all',
  'server.shutdown': [],
  'session.revoked': [],
  ready: [],
  error: [],
};

/** Mọi loại tin trên WS (để test so với hợp đồng). */
export const EVENT_KINDS = Object.keys(KIND_KEYS) as EventKind[];

/**
 * Query key của dữ liệu chỉ có ở thiết bị này hoặc không đổi theo cửa hàng, nên không có sự kiện:
 * `connection` (vỏ ứng dụng), `os-printers` (máy in của hệ điều hành), `permissions` (danh mục
 * quyền dựng sẵn).
 */
export const LOCAL_QUERY_KEYS: readonly string[] = ['connection', 'os-printers', 'permissions'];

type EventLike = Pick<ServerEvent, 'kind'> & Partial<Pick<ServerEvent, 'ids' | 'truncated'>>;

/** Query key cần làm mới cho một sự kiện; `'all'` khi phải làm mới toàn bộ. */
export function keysForEvent(e: EventLike): 'all' | string[] {
  const keys = KIND_KEYS[e.kind] as readonly string[] | 'all' | undefined;
  if (keys === undefined) return 'all'; // kind lạ từ máy chính mới hơn: an toàn là làm mới hết.
  if (keys === 'all') return 'all';
  if (keys.length === 0) return [];
  if (e.truncated) return 'all';
  const out = [...keys];
  // `settings.changed` mang khoá cài đặt; cấu hình máy in theo thiết bị là `printer.<device_id>`.
  if (e.kind === 'settings.changed' && e.ids?.some((id) => id.startsWith('printer.'))) {
    out.push('printer-config');
  }
  return out;
}

/** Mọi query key có ít nhất một sự kiện làm mới (test RF3). */
export function refreshedKeys(): Set<string> {
  const out = new Set<string>(['printer-config']);
  for (const keys of Object.values(KIND_KEYS)) if (keys !== 'all') keys.forEach((k) => out.add(k));
  return out;
}
