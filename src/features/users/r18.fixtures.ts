import { useSession } from '@/stores/session';
import type { Role } from './rolesModel';

export function json(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

export const PERMS = [
  { key: 'product.view', label: 'Xem hàng hoá' },
  { key: 'product.edit', label: 'Thêm, sửa hàng hoá' },
  { key: 'sale.sell', label: 'Bán hàng' },
  { key: 'sale.discount', label: 'Giảm giá' },
  { key: 'system.users', label: 'Quản lý người dùng, vai trò' },
];

const grant = (permission: string, value: number | null = null) => ({ permission, value });

export const ROLES: Role[] = [
  {
    id: 'r-owner',
    name: 'Chủ cửa hàng',
    is_builtin: true,
    code: 'owner',
    permissions: PERMS.map((p) => grant(p.key)),
  },
  {
    id: 'r-cashier',
    name: 'Thu ngân',
    is_builtin: true,
    code: 'cashier',
    permissions: [grant('sale.sell'), grant('sale.discount', 5)],
  },
  {
    id: 'r-big',
    name: 'Quản lý kho',
    is_builtin: false,
    code: null,
    permissions: [grant('product.edit'), grant('sale.sell')],
  },
  {
    id: 'r-mgr',
    name: 'Quản lý ca',
    is_builtin: false,
    code: null,
    permissions: [grant('system.users'), grant('sale.sell'), grant('sale.discount', 10)],
  },
];

/** Người dùng không phải chủ: có system.users, sale.discount tối đa 10%, không có product.edit. */
export function loginAsManager() {
  useSession.setState({
    permissions: ['system.users', 'sale.sell', 'sale.discount', 'product.view'],
    discountMaxPct: 10,
    user: {
      id: 'u-mgr',
      username: 'ql',
      display_name: 'Quản lý',
      role_id: 'r-mgr',
      role_name: 'Quản lý ca',
      active: true,
      has_pin: false,
    },
  });
}
