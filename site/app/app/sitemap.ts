import { posts } from '@/lib/posts';
import type { MetadataRoute } from 'next';
import { source } from '@/lib/source';
import { siteUrl } from '@/lib/seo';

export const dynamic = 'force-static';

// Public pages, articles and documentation.
export default function sitemap(): MetadataRoute.Sitemap {
  return [
    { url: siteUrl, changeFrequency: 'weekly', priority: 1 },
    ...posts.map(({ slug }) => ({ url: siteUrl + '/blog/' + slug })),
    ...['/pricing', '/blog', '/early-access', '/changelog', '/feedback'].map((path) => ({ url: siteUrl + path })),
    ...source.getPages().map((page) => ({
      url: `${siteUrl}${page.url}`,
      changeFrequency: 'weekly' as const,
      priority: page.url === '/docs' ? 0.8 : 0.6,
    })),
  ];
}
