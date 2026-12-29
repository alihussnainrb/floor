import type { Metadata } from 'next';

// Floor's site address (crates/docs FLOOR_SITE, console src/lib/floor.ts). Every canonical link,
// share card and sitemap entry is built from it.
export const siteUrl = 'https://usefloor.dev';
export const siteName = 'Floor';
// The home page's headline, in its two lines: also the share image's (scripts/brand-images.mjs).
export const headline = ['Every device', 'needs a floor.'] as const;
export const tagline = headline.join(' ');
// What Floor is, in plain words: the home page's title in search results and shared links, where the
// headline alone wouldn't say it.
export const siteKind = 'The open-source IoT platform';
export const siteDescription =
  'Connect your devices, watch them live, roll out updates in stages and fix problems remotely. Do it in the console, or ask Claude, Cursor or Codex to.';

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
