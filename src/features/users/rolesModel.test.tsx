import { renderHook } from '@testing-library/react';
import type { ReactNode } from 'react';
import { useSession } from '@/stores/session';
import { loginAsManager, PERMS, ROLES } from './r18.fixtures';
import { groupPermissions, useActorScope } from './rolesModel';

const wrap = ({ children }: { children: ReactNode }) => <>{children}</>;

describe('groupPermissions', () => {
  it('trả 8 nhóm theo thứ tự mục 5.5 của spec', () => {
    const keys = [
      'system.backup',
      'report.sales',
      'cash.shift',
      'partner.view',
      'sale.sell',
      'stocktake.count',
      'purchase.create',
      'product.view',
    ].map((key) => ({ key, label: key }));
    expect(groupPermissions(keys).map((g) => g.title)).toEqual([
      'Hàng hoá',
      'Nhập kho',
      'Kiểm kho',
      'Bán hàng',
      'Khách hàng / NCC',
      'Sổ quỹ / ca',
      'Báo cáo',
      'Hệ thống',
    ]);
  });

  it('quyền lạ vào nhóm Khác, nhóm rỗng bị bỏ', () => {
    const g = groupPermissions([{ key: 'zzz.x', label: 'X' }]);
    expect(g.map((x) => x.title)).toEqual(['Khác']);
  });
});

describe('useActorScope', () => {
  beforeEach(() => useSession.setState(useSession.getInitialState(), true));

  it('chủ cửa hàng cấp được mọi quyền, không giới hạn giảm giá', () => {
    useSession.setState({ permissions: [], user: { ...managerUser(), role_id: 'r-owner' } });
    const { result } = renderHook(() => useActorScope(ROLES), { wrapper: wrap });
    expect(result.current.isOwner).toBe(true);
    expect(result.current.canGrant('product.edit')).toBe(true);
    expect(result.current.covers(ROLES[0]!.permissions)).toBe(true);
  });

  it('người không phải chủ chỉ cấp quyền mình có và giảm giá không quá mức của mình', () => {
    loginAsManager();
    const { result } = renderHook(() => useActorScope(ROLES), { wrapper: wrap });
    const s = result.current;
    expect(s.isOwner).toBe(false);
    expect(s.canGrant('sale.sell')).toBe(true);
    expect(s.canGrant('product.edit')).toBe(false);
    expect(s.discountCap).toBe(10);
    const byId = (id: string) => ROLES.find((r) => r.id === id)!.permissions;
    expect(s.covers(byId('r-cashier'))).toBe(true); // giảm giá 5 <= 10
    expect(s.covers(byId('r-big'))).toBe(false); // có product.edit
    expect(s.covers(byId('r-owner'))).toBe(false);
    expect(s.covers([{ permission: 'sale.discount', value: 15 }])).toBe(false);
    expect(s.covers([{ permission: 'sale.discount', value: null }])).toBe(false);
  });

  it('danh sách quyền mẫu có đủ khoá dùng trong test', () => {
    expect(PERMS.map((p) => p.key)).toContain('sale.discount');
  });
});

function managerUser() {
  return {
    id: 'u',
    username: 'u',
    display_name: 'u',
    role_id: 'r-mgr',
    role_name: 'r',
    active: true,
    has_pin: false,
  };
}
