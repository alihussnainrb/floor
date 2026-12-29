import type { Metadata } from 'next';

// Floor's site address (crates/docs FLOOR_SITE, console src/lib/floor.ts). Every canonical link,
// share card and sitemap entry is built from it.
export const siteUrl = 'https://usefloor.dev';
export const siteName = 'Floor';
// The home page's headline, in its two lines: also the share image's (scripts/brand-images.mjs).
export const headline = ['Tell your AI agent.', 'Your devices do it.'] as const;
export const tagline = headline.join(' ');
export const siteDescription =
  'The IoT platform for AI agents. Connect devices, see their live data, update a whole fleet safely, and run the backend and database behind it in one place.';

// public/og.png, made by scripts/brand-images.mjs.
export const shareImage = {
  url: '/og.png',
  width: 1200,
  height: 630,
  alt: `Floor · ${tagline}`,
};

/**
 * A page's canonical link and its share cards (Open Graph and X). Next replaces a parent's
 * `openGraph` and `twitter` objects rather than merging them, so every page sets all of it.
 */
export function pageMeta({
  title,
  description,
  path,
  type = 'website',
}: {
  title: string;
  description: string;
  path: string;
  type?: 'website' | 'article';
}): Metadata {
  return {
    alternates: { canonical: path },
    openGraph: {
      type,
      siteName,
      locale: 'en_US',
      url: path,
      title,
      description,
      images: [shareImage],
    },
    twitter: {
      card: 'summary_large_image',
      title,
      description,
      images: [shareImage],
    },
  };
}
