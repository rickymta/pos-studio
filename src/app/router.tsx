import { createHashRouter, Navigate } from 'react-router';
import { GroupsPage } from '@/features/catalog/GroupsPage';
import { ProductListPage } from '@/features/catalog/ProductListPage';
import { SuppliersPage } from '@/features/catalog/SuppliersPage';
import { ImportPage } from '@/features/import/ImportPage';
import { PosPage } from '@/features/pos/PosPage';
import { PurchaseFormPage } from '@/features/purchasing/PurchaseFormPage';
import { PurchaseListPage } from '@/features/purchasing/PurchaseListPage';
import { PurchaseReturnDetailPage } from '@/features/purchasing/PurchaseReturnDetailPage';
import { PurchaseReturnListPage } from '@/features/purchasing/PurchaseReturnListPage';
import { PurchaseReturnPage } from '@/features/purchasing/PurchaseReturnPage';
import { StoreSettingsPage } from '@/features/settings/StoreSettingsPage';
import { StockPage } from '@/features/stock/StockPage';
import { StocktakeListPage } from '@/features/stocktake/StocktakeListPage';
import { StocktakePage } from '@/features/stocktake/StocktakePage';
import { RolesPage } from '@/features/users/RolesPage';
import { UsersPage } from '@/features/users/UsersPage';
import { Layout } from './Layout';
import { RequirePermission } from './RequirePermission';

export function createAppRouter() {
  return createHashRouter([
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
        { index: true, element: <Navigate to="/products" replace /> },
        { path: 'products', element: <ProductListPage /> },
        { path: 'categories', element: <GroupsPage /> },
        { path: 'suppliers', element: <SuppliersPage /> },
        { path: 'purchases', element: <PurchaseListPage /> },
        { path: 'purchases/:id', element: <PurchaseFormPage /> },
        { path: 'purchase-returns', element: <PurchaseReturnListPage /> },
        { path: 'purchase-returns/new', element: <PurchaseReturnPage /> },
        { path: 'purchase-returns/:id', element: <PurchaseReturnDetailPage /> },
        { path: 'stocktakes', element: <StocktakeListPage /> },
        { path: 'stocktakes/:id', element: <StocktakePage /> },
        { path: 'stock', element: <StockPage /> },
        { path: 'import', element: <ImportPage /> },
        { path: 'users', element: <UsersPage /> },
        { path: 'roles', element: <RolesPage /> },
        { path: 'settings', element: <StoreSettingsPage /> },
      ],
    },
  ]);
}
