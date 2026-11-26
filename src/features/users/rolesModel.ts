import { useQuery } from '@tanstack/react-query';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

export type Role = components['schemas']['RoleDto'];
export type Grant = components['schemas']['PermissionGrantDto'];
export type PermissionInfo = components['schemas']['PermissionInfoDto'];
export type User = components['schemas']['UserDto'];

export const DISCOUNT_KEY = 'sale.discount';
export const OWNER_CODE = 'owner';

export const isOwnerRole = (r: Role | undefined): boolean => r?.code === OWNER_CODE;

/** Nhóm quyền theo tiền tố khoá (`product.view` → `product`), theo bảng ở mục 5.5 của spec. */
export function groupPermissions(
  perms: PermissionInfo[],
): { title: string; items: PermissionInfo[] }[] {
  const groups = vi.roles.groups as Record<string, string>;
  const order = Object.keys(groups);
  const buckets = new Map<string, PermissionInfo[]>();
  for (const p of perms) {
    const prefix = p.key.split('.')[0] ?? '';
    const k = prefix in groups ? prefix : 'other';
    buckets.set(k, [...(buckets.get(k) ?? []), p]);
  }
  return order
    .filter((k) => buckets.has(k))
    .map((k) => ({ title: groups[k] ?? k, items: buckets.get(k) ?? [] }));
}

export interface ActorScope {
  isOwner: boolean;
  /** Có được cấp quyền `key` cho người khác không (chủ: mọi quyền; người khác: chỉ quyền mình có). */
  canGrant: (key: string) => boolean;
  /** Mức giảm giá tối đa được cấp; `undefined` = không giới hạn thêm ngoài 100. */
  discountCap?: number;
  /** Tập quyền của vai trò có nằm trong quyền của người dùng hiện tại không. */
  covers: (grants: Grant[]) => boolean;
}

/** Quy tắc R18: người không phải chủ chỉ cấp được quyền (và mức giảm giá) mà chính họ có. Máy chủ vẫn là nơi quyết định. */
export function useActorScope(roles: Role[] | undefined): ActorScope {
  const roleId = useSession((s) => s.user?.role_id);
  const permissions = useSession((s) => s.permissions);
  const cap = useSession((s) => s.discountMaxPct);
  const isOwner = isOwnerRole(roles?.find((r) => r.id === roleId));
  const canGrant = (key: string) => isOwner || permissions.includes(key);
  const discountCap = isOwner ? undefined : cap;
  return {
    isOwner,
    canGrant,
    discountCap,
    covers: (grants) =>
      grants.every(
        (g) =>
          canGrant(g.permission) &&
          (g.permission !== DISCOUNT_KEY ||
            discountCap === undefined ||
            (g.value ?? Infinity) <= discountCap),
      ),
  };
}

export function useRoles(enabled = true) {
  const api = useApi();
  return useQuery({
    queryKey: ['roles'],
    queryFn: () => api.get<Role[]>('/api/v1/roles'),
    enabled,
  });
}

export function usePermissionInfos() {
  const api = useApi();
  return useQuery({
    queryKey: ['permissions'],
    queryFn: () => api.get<PermissionInfo[]>('/api/v1/permissions'),
    staleTime: Infinity,
  });
}
