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

export default async function Page(props: PageProps<'/docs/[[...slug]]'>) {
  const params = await props.params;
  const page = source.getPage(params.slug);
  if (!page) notFound();

  const MDX = page.data.body;
  const PageLink = createRelativeLink(source, page);
  // The static export also publishes a Markdown version for each page.
  const markdownUrl = page.url === '/docs' ? '/docs/index.md' : `${page.url}.md`;

  return (
    <DocsPage toc={page.data.toc} full={page.data.full}>
      {page.url === '/docs' ? (
        <div className="docs-welcome">
          <DocsTitle>
            Floor <em>docs.</em>
          </DocsTitle>
          <DocsDescription>{page.data.description}</DocsDescription>
        </div>
      ) : (
        <div className="docs-heading">
          <DocsTitle>{page.data.title}</DocsTitle>
          <DocsDescription>{page.data.description}</DocsDescription>
        </div>
      )}
      <div className="flex flex-row gap-2 items-center border-b pb-6">
        <MarkdownCopyButton markdownUrl={markdownUrl} />
        <ViewOptionsPopover markdownUrl={markdownUrl} />
      </div>
      <DocsBody>
        <MDX
          components={getMDXComponents({
            // Links to pages go through Next (prefetched, client-side); floord's own files
            // (llms.txt, a page's .md) are plain links.
            a: (props) => (/\.(txt|md)$/.test(props.href ?? '') ? <a {...props} /> : <PageLink {...props} />),
          })}
        />
      </DocsBody>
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
