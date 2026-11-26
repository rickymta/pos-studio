import { createHashRouter, Navigate } from 'react-router';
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
        {
          path: 'products',
          element: <Placeholder perm="product.view" title={vi.nav.products} />,
        },
        {
          path: 'categories',
          element: <Placeholder perm="product.view" title={vi.nav.categories} />,
        },
        {
          path: 'suppliers',
          element: <Placeholder perm="partner.view" title={vi.nav.suppliers} />,
        },
        { path: 'users', element: <Placeholder perm="system.users" title={vi.nav.users} /> },
        {
          path: 'settings',
          element: <Placeholder perm="system.settings" title={vi.nav.settings} />,
        },
      ],
    },
  ]);
}
