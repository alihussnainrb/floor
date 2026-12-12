import type { Metadata } from 'next';
import { EarlyAccess } from '@/components/landing/early-access';
import { FeatureRequest } from '@/components/landing/feature-request';
import { Changelog, Footer, Products } from '@/components/landing/more';
import { Nav } from '@/components/landing/nav';
import { DevicesAndHow, Faq, Run, Safe } from '@/components/landing/sections';
import { Hero } from '@/components/landing/hero';
import { Ways } from '@/components/landing/ways';
import { pageMeta, siteDescription, siteName, siteUrl, tagline } from '@/lib/seo';
import '@/components/landing/landing.css';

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
    <div className="f-lp">
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(structuredData).replace(/</g, '\\u003c') }}
      />
      <Nav />
      <main>
        <Hero />
        <Ways />
        <DevicesAndHow />
        <Safe />
        <Products />
        <Run />
        <Changelog />
        <Faq />
        <EarlyAccess />
        <FeatureRequest />
      </main>
      <Footer />
    </div>
  );
}
