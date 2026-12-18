import { ArrowRight, ArrowUpRight, Terminal } from 'lucide-react';
import Link from 'next/link';
import Image from 'next/image';
import type { ReactNode } from 'react';
import { DocsTitle, DocsDescription } from 'fumadocs-ui/layouts/notebook/page';
import { Hardware } from '@/components/landing/infrastructure';
import { guideArt } from './guide-art';

export function Welcome({ description }: { description?: string }) {
  return (
    <header className="docs-welcome">
      <DocsTitle>
        Floor <span>docs</span>
      </DocsTitle>
      <DocsDescription>{description}</DocsDescription>
      <div className="docs-actions">
        <Link href="/docs/start/first-backend">
          Quickstart <ArrowRight size={16} />
        </Link>
        <Link href="/docs/start/install">
          <Terminal size={16} /> Install CLI
        </Link>
      </div>
      <Hardware part="manual" />
    </header>
  );
}

export function Directory({ children }: { children: ReactNode }) {
  return <div className="docs-directory not-prose">{children}</div>;
}

type CardProps = {
  icon: ReactNode;
  title: string;
  href: string;
  children: ReactNode;
};

export function GuideCard({ icon, title, href, children }: CardProps) {
  const featured = href.startsWith('/docs/start/') || href === '/docs/ship/deploy';
  const { part } = guideArt(href);
  return (
    <Link href={href} className="docs-card" data-card data-featured={featured}>
      {featured ? (
        <span className="docs-model">
          <Image src={'/hardware/' + part + '.webp'} width={208} height={208} alt="" />
        </span>
      ) : (
        <span className="docs-icon">{icon}</span>
      )}
      <div>
        <h3>{title}</h3>
        <p>{children}</p>
      </div>
      <ArrowUpRight aria-hidden="true" size={16} />
    </Link>
  );
}
