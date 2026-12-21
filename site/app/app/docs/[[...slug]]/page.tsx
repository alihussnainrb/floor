import { ChevronRight } from 'lucide-react';
import Link from 'next/link';
import { Hardware } from '@/components/landing/infrastructure';
import { Welcome, Directory, GuideCard } from '../directory';
import { guideArt } from '../guide-art';
import { source } from '@/lib/source';
import {
  DocsBody,
  DocsDescription,
  DocsPage,
  DocsTitle,
  MarkdownCopyButton,
  ViewOptionsPopover,
} from 'fumadocs-ui/layouts/notebook/page';
import { notFound } from 'next/navigation';
import { getMDXComponents } from '@/components/mdx';
import type { Metadata } from 'next';
import { createRelativeLink } from 'fumadocs-ui/mdx';
import { pageMeta } from '@/lib/seo';

const sections: Record<string, string> = {
  start: 'Start',
  build: 'Build',
  ship: 'Ship',
  services: 'Services',
  reference: 'Reference',
};

export default async function Page(props: PageProps<'/docs/[[...slug]]'>) {
  const params = await props.params;
  const page = source.getPage(params.slug);
  if (!page) notFound();

  const MDX = page.data.body;
  const PageLink = createRelativeLink(source, page);
  const home = page.url === '/docs';
  const section = params.slug?.[0];
  const { part } = guideArt(page.url);
  // The static export also publishes a Markdown version for each page.
  const markdownUrl = home ? '/docs/index.md' : `${page.url}.md`;
  const actions = (
    <div className="docs-tools">
      <MarkdownCopyButton markdownUrl={markdownUrl} />
      <ViewOptionsPopover markdownUrl={markdownUrl} />
    </div>
  );

  return (
    <DocsPage
      toc={page.data.toc}
      full={home || page.data.full}
      className={home ? 'docs-home' : 'docs-guide'}
      breadcrumb={{ enabled: false }}
      tableOfContent={{ single: true }}
      tableOfContentPopover={{ enabled: home ? false : undefined }}
      footer={{ enabled: !home, className: 'docs-pagination' }}
    >
      {home ? (
        <Welcome description={page.data.description} />
      ) : (
        <header className="docs-heading">
          <div className="docs-topline">
            <nav aria-label="Breadcrumb">
              <Link href="/docs">Docs</Link>
              {section && (
                <>
                  <ChevronRight size={14} />
                  {sections[section] ?? section}
                </>
              )}
            </nav>
            {actions}
          </div>
          <DocsTitle>{page.data.title}</DocsTitle>
          <DocsDescription>{page.data.description}</DocsDescription>
          <Hardware part={part} />
        </header>
      )}
      <DocsBody>
        <MDX
          components={getMDXComponents({
            ...(home && { Cards: Directory, Card: GuideCard }),
            // Links to pages go through Next (prefetched, client-side); floord's own files
            // (llms.txt, a page's .md) are plain links.
            a: (props) => (/\.(txt|md)$/.test(props.href ?? '') ? <a {...props} /> : <PageLink {...props} />),
          })}
        />
      </DocsBody>
      {home && actions}
    </DocsPage>
  );
}

export async function generateStaticParams() {
  return source.generateParams();
}

export async function generateMetadata(props: PageProps<'/docs/[[...slug]]'>): Promise<Metadata> {
  const params = await props.params;
  const page = source.getPage(params.slug);
  if (!page) notFound();

  const description = page.data.description ?? "Floor's docs.";
  return {
    title: page.data.title,
    description,
    ...pageMeta({
      title: page.url === '/docs' ? 'Floor docs' : `${page.data.title} · Floor docs`,
      description,
      path: page.url,
      type: page.url === '/docs' ? 'website' : 'article',
    }),
  };
}
