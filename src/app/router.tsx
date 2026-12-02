import { createHashRouter, Navigate } from 'react-router';
import type { RouteObject } from 'react-router';
import { BackupPage } from '@/features/backup/BackupPage';
import { CashBookPage } from '@/features/cash/CashBookPage';
import { ShiftPage } from '@/features/cash/ShiftPage';
import { GroupsPage } from '@/features/catalog/GroupsPage';
import { ProductListPage } from '@/features/catalog/ProductListPage';
import { SuppliersPage } from '@/features/catalog/SuppliersPage';
import { CustomersPage } from '@/features/customers/CustomersPage';
import { DevicesPage } from '@/features/devices/DevicesPage';
import { ImportPage } from '@/features/import/ImportPage';
import { LabelsPage } from '@/features/labels/LabelsPage';
import { PosPage } from '@/features/pos/PosPage';
import { PurchaseFormPage } from '@/features/purchasing/PurchaseFormPage';
import { PurchaseListPage } from '@/features/purchasing/PurchaseListPage';
import { PurchaseReturnDetailPage } from '@/features/purchasing/PurchaseReturnDetailPage';
import { PurchaseReturnListPage } from '@/features/purchasing/PurchaseReturnListPage';
import { PurchaseReturnPage } from '@/features/purchasing/PurchaseReturnPage';
import { OverviewPage } from '@/features/reports/OverviewPage';
import { ReportsPage } from '@/features/reports/ReportsPage';
import { InvoiceDetailPage } from '@/features/sales/InvoiceDetailPage';
import { InvoiceListPage } from '@/features/sales/InvoiceListPage';
import { SaleReturnDetailPage } from '@/features/sales/SaleReturnDetailPage';
import { SaleReturnListPage } from '@/features/sales/SaleReturnListPage';
import { SaleReturnPage } from '@/features/sales/SaleReturnPage';
import { StoreSettingsPage } from '@/features/settings/StoreSettingsPage';
import { StockPage } from '@/features/stock/StockPage';
import { StocktakeListPage } from '@/features/stocktake/StocktakeListPage';
import { StocktakePage } from '@/features/stocktake/StocktakePage';
import { RolesPage } from '@/features/users/RolesPage';
import { UsersPage } from '@/features/users/UsersPage';
import { Layout } from './Layout';
import { RequirePermission } from './RequirePermission';

/** Route của ứng dụng desktop (tách ra để test dựng bằng `createMemoryRouter`). */
export const appRoutes: RouteObject[] = [
  // Màn bán hàng toàn màn hình, ngoài Layout.
  {
    path: '/pos',
    element: (
      <RequirePermission perm="sale.sell">
        <PosPage />
      </RequirePermission>
    ),
  },
  {
    path: '/',
    element: <Layout />,
    children: [
      // Trang mặc định cho mọi người đăng nhập desktop (T22); mỗi thẻ theo quyền.
      { index: true, element: <Navigate to="/overview" replace /> },
      { path: 'overview', element: <OverviewPage /> },
      { path: 'reports', element: <ReportsPage /> },
      { path: 'products', element: <ProductListPage /> },
      { path: 'categories', element: <GroupsPage /> },
      { path: 'invoices', element: <InvoiceListPage /> },
      { path: 'invoices/:id', element: <InvoiceDetailPage /> },
      { path: 'sale-returns', element: <SaleReturnListPage /> },
      { path: 'sale-returns/new', element: <SaleReturnPage /> },
      { path: 'sale-returns/:id', element: <SaleReturnDetailPage /> },
      { path: 'customers', element: <CustomersPage /> },
      { path: 'shifts', element: <ShiftPage /> },
      { path: 'cash-book', element: <CashBookPage /> },
      { path: 'suppliers', element: <SuppliersPage /> },
      { path: 'purchases', element: <PurchaseListPage /> },
      { path: 'purchases/:id', element: <PurchaseFormPage /> },
      { path: 'purchase-returns', element: <PurchaseReturnListPage /> },
      { path: 'purchase-returns/new', element: <PurchaseReturnPage /> },
      { path: 'purchase-returns/:id', element: <PurchaseReturnDetailPage /> },
      { path: 'stocktakes', element: <StocktakeListPage /> },
      { path: 'stocktakes/:id', element: <StocktakePage /> },
      { path: 'stock', element: <StockPage /> },
      { path: 'labels', element: <LabelsPage /> },
      { path: 'import', element: <ImportPage /> },
      { path: 'users', element: <UsersPage /> },
      { path: 'roles', element: <RolesPage /> },
      { path: 'devices', element: <DevicesPage /> },
      { path: 'settings', element: <StoreSettingsPage /> },
      {
        path: 'backup',
        element: (
          <RequirePermission perm="system.backup">
            <BackupPage />
          </RequirePermission>
        ),
      },
    ],
  },
];

export function createAppRouter() {
  return createHashRouter(appRoutes);
}
