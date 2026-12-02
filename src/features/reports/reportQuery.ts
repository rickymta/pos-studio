// Truy vấn báo cáo `['report', kind, params]` và tham số chung của trang Báo cáo (đọc từ URL).
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import type { UseQueryResult } from '@tanstack/react-query';
import type { ReportGroup } from '@/components/dateRange';
import { useApi } from '@/lib/api/hooks';

export type QueryParams = Record<string, string | number | boolean | undefined>;

/** Trạng thái chung của trang (đọc từ URL). */
export interface ReportCtx {
  from: string;
  to: string;
  group: ReportGroup;
  /** Tham số khác trên URL (bộ lọc của từng tab); thiếu → `''`. */
  param: (key: string) => string;
  /** Ghi tham số lên URL (`''` / `null` là bỏ). */
  set: (patch: Record<string, string | null>) => void;
}

/** Bỏ tham số rỗng để query key ổn định (và URL gọn). */
export function compact(q: QueryParams): QueryParams {
  const out: QueryParams = {};
  for (const [k, v] of Object.entries(q)) if (v !== undefined && v !== '') out[k] = v;
  return out;
}

/**
 * Truy vấn báo cáo: key `['report', kind, params]`. Sự kiện chỉ đánh dấu cũ (T13), nên
 * `staleTime: Infinity` — `isStale` chỉ bật khi bị đánh dấu, và không tự chạy lại khi quay lại
 * cửa sổ. Đổi bộ lọc vẫn giữ số cũ trên màn trong lúc tải (`keepPreviousData`).
 */
export function useReport<T>(kind: string, path: string, params: QueryParams): UseQueryResult<T> {
  const api = useApi();
  return useQuery({
    queryKey: ['report', kind, params],
    queryFn: () => api.get<T>(`/api/v1/reports/${path}`, params),
    placeholderData: keepPreviousData,
    staleTime: Infinity,
    refetchOnWindowFocus: false,
  });
}

/** Tham số lọc bán hàng trên URL (chung cho Doanh thu, Lợi nhuận, Hàng bán chạy). */
export const SALES_FILTER_KEYS = ['shift_id', 'cashier_id', 'device_id', 'category_id'] as const;

export function salesFilters(ctx: ReportCtx): QueryParams {
  const out: QueryParams = {};
  for (const k of SALES_FILTER_KEYS) out[k] = ctx.param(k);
  return compact(out);
}

/** Tham số của `/reports/sales` (Doanh thu và Lợi nhuận dùng chung một truy vấn). */
export function salesParams(ctx: ReportCtx): QueryParams {
  return { from: ctx.from, to: ctx.to, group: ctx.group, ...salesFilters(ctx) };
}
