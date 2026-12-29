import { LatestPosts } from '@/components/landing/blog';
import { CompanyStories } from '@/components/landing/company-stories';
import type { Metadata } from 'next';
import { Hero, Hosting, Questions, Invite } from '@/components/landing/sections';
import { PricingSummary } from '@/components/landing/pricing';
import { Platform } from '@/components/landing/platform';
import { Developer } from '@/components/landing/install';
import { ToolLogos } from '@/components/landing/tool-logos';
import { pageMeta, siteDescription, siteKind, siteName, siteUrl } from '@/lib/seo';
const title = `${siteName} · ${siteKind}`;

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
        <CompanyStories />
        <Developer />
        <Hosting />
        <PricingSummary />
        <LatestPosts />
        <Questions />
        <Invite />
      </main>
    </>
  );
}
