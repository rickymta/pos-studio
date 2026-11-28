import { createHashRouter, Navigate } from 'react-router';
import type { RouteObject } from 'react-router';
import { HomePage } from '@/features/mobile/HomePage';
import { LookupPage } from '@/features/mobile/lookup/LookupPage';
import { MorePage } from '@/features/mobile/MorePage';
import { PhotoPage, PhotoPickPage } from '@/features/mobile/photos/PhotoPage';
import { MobilePurchaseListPage } from '@/features/mobile/purchasing/MobilePurchaseListPage';
import { MobilePurchasePage } from '@/features/mobile/purchasing/MobilePurchasePage';
import { MobileStocktakeListPage } from '@/features/mobile/stocktake/MobileStocktakeListPage';
import { MobileStocktakePage } from '@/features/mobile/stocktake/MobileStocktakePage';
import { vi } from '@/locales/vi';
import { MobileLayout } from './MobileLayout';
import type { MobileHandle } from './MobileLayout';

const titles = vi.mobile.titles;
const h = (title: string): MobileHandle => ({ title });

/**
 * Route của giao diện điện thoại (A4, A13): chỉ chọn việc, tra cứu, nhập hàng, kiểm kho, ảnh và
 * tài khoản / thiết bị. Không có bán hàng, ca, sổ quỹ, cài đặt, cân bằng kho; path lạ về `/`.
 */
export const mobileRoutes: RouteObject[] = [
  {
    path: '/',
    element: <MobileLayout />,
    children: [
      { index: true, element: <HomePage />, handle: h(titles.home) },
      { path: 'lookup', element: <LookupPage />, handle: h(titles.lookup) },
      { path: 'purchases', element: <MobilePurchaseListPage />, handle: h(titles.purchases) },
      { path: 'purchases/:id', element: <MobilePurchasePage />, handle: h(titles.purchase) },
      { path: 'stocktakes', element: <MobileStocktakeListPage />, handle: h(titles.stocktakes) },
      { path: 'stocktakes/:id', element: <MobileStocktakePage />, handle: h(titles.stocktake) },
      { path: 'photos', element: <PhotoPickPage />, handle: h(titles.photos) },
      { path: 'photos/:productId', element: <PhotoPage />, handle: h(titles.photos) },
      { path: 'more', element: <MorePage />, handle: h(titles.more) },
      { path: '*', element: <Navigate to="/" replace /> },
    ],
  },
];

export function createMobileRouter() {
  return createHashRouter(mobileRoutes);
}
