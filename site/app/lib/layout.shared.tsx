import type { BaseLayoutProps } from 'fumadocs-ui/layouts/shared';
import { FloorLogo } from '@/components/logo';
import { ProductMenus } from '@/components/landing/product-menus';

export function baseOptions(): BaseLayoutProps {
  return {
    nav: {
      title: (
        <>
          <span aria-hidden="true">
            <FloorLogo className="w-[84px] text-fd-foreground" />
          </span>
          <span className="sr-only">Floor home</span>
        </>
      ),
      url: '/',
      children: (
        <>
          <a className="docs-badge" href="/docs">
            Docs
          </a>
          <ProductMenus />
        </>
      ),
    },
    links: [
      { text: 'Quickstart', url: '/docs/start/first-backend', active: 'none' },
      { text: 'Reference', url: '/docs/reference/crate', active: 'none' },
      { text: 'Blog', url: '/blog', active: 'none' },
      { text: 'llms.txt', url: '/docs/llms.txt', external: true },
      { type: 'button', text: 'Console', url: '/login', external: true },
    ],
  };
}
