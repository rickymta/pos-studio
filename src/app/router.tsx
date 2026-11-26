import { createHashRouter, Navigate } from 'react-router';
import { GroupsPage } from '@/features/catalog/GroupsPage';
import { ProductListPage } from '@/features/catalog/ProductListPage';
import { SuppliersPage } from '@/features/catalog/SuppliersPage';
import { StoreSettingsPage } from '@/features/settings/StoreSettingsPage';
import { RolesPage } from '@/features/users/RolesPage';
import { UsersPage } from '@/features/users/UsersPage';
import { Layout } from './Layout';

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
        { path: 'users', element: <UsersPage /> },
        { path: 'roles', element: <RolesPage /> },
        { path: 'settings', element: <StoreSettingsPage /> },
      ],
    },
  ]);
}
