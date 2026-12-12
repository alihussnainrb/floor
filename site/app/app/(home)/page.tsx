import type { Metadata } from 'next';
import { Hero, Hosting, Questions, Invite } from '@/components/landing/sections';
import { Platform } from '@/components/landing/platform';
import { Developer } from '@/components/landing/install';
import { ToolLogos } from '@/components/landing/tool-logos';
import { pageMeta, siteDescription, siteName, siteUrl, tagline } from '@/lib/seo';
const title = `${siteName} · ${tagline.charAt(0).toLowerCase()}${tagline.slice(1)}`;

export const metadata: Metadata = {
  title: { absolute: title },
  description: siteDescription,
  ...pageMeta({ title, description: siteDescription, path: '/' }),
};

// What search engines read about the site and who makes it (schema.org, as JSON-LD).
const structuredData = {
  '@context': 'https://schema.org',
  '@graph': [
    {
      '@type': 'WebSite',
      '@id': `${siteUrl}/#website`,
      url: siteUrl,
      name: siteName,
      description: siteDescription,
      publisher: { '@id': `${siteUrl}/#organization` },
    },
    {
      '@type': 'Organization',
      '@id': `${siteUrl}/#organization`,
      name: siteName,
      url: siteUrl,
      logo: `${siteUrl}/icon-512.png`,
      sameAs: ['https://github.com/alihussnainrb/floor'],
    },
  ],
};

export default function Landing() {
  return (
    <>
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(structuredData).replace(/</g, '\\u003c') }}
      />
      <main id="main">
        <Hero />
        <ToolLogos />
        <Platform />
        <Developer />
        <Hosting />
        <Questions />
        <Invite />
      </main>
    </>
  );
}
