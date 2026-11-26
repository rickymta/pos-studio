import { createHashRouter, Navigate } from 'react-router';
import { GroupsPage } from '@/features/catalog/GroupsPage';
import { ProductListPage } from '@/features/catalog/ProductListPage';
import { SuppliersPage } from '@/features/catalog/SuppliersPage';
import { vi } from '@/locales/vi';
import { Layout } from './Layout';
import { Placeholder } from './Placeholder';

export function createAppRouter() {
  return createHashRouter([
    {
      path: '/',
      element: <Layout />,
      children: [
        { index: true, element: <Navigate to="/products" replace /> },
        { path: 'products', element: <ProductListPage /> },
        { path: 'categories', element: <GroupsPage /> },
        { path: 'suppliers', element: <SuppliersPage /> },
        { path: 'users', element: <Placeholder perm="system.users" title={vi.nav.users} /> },
        {
          path: 'settings',
          element: <Placeholder perm="system.settings" title={vi.nav.settings} />,
        },
      ],
    },
  ]);
}
