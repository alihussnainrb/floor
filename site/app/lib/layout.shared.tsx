import type { BaseLayoutProps } from 'fumadocs-ui/layouts/shared';
import { FloorLogo } from '@/components/logo';

export function baseOptions(): BaseLayoutProps {
  return {
    nav: {
      title: (
        <span className="flex items-center gap-2.5">
          <FloorLogo className="h-[22px] w-auto text-fd-foreground" />
          <span className="rounded-full border px-2 py-0.5 text-xs font-medium text-fd-muted-foreground">
            Docs
          </span>
        </span>
      ),
      url: '/docs',
    },
    links: [
      { text: 'Home', url: '/', active: 'none' },
      { text: 'Quickstart', url: '/docs/start/first-backend', active: 'none' },
      { text: 'Reference', url: '/docs/reference/crate', active: 'none' },
      { text: 'llms.txt', url: '/docs/llms.txt', external: true },
      { type: 'button', text: 'Console', url: '/login', external: true },
    ],
  };
}
