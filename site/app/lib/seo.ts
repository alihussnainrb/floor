import type { Metadata } from 'next';

// Floor's site address (crates/docs FLOOR_SITE, console src/lib/floor.ts). Every canonical link,
// share card and sitemap entry is built from it.
export const siteUrl = 'https://usefloor.dev';
export const siteName = 'Floor';
export const tagline = 'The backend for connected products';
export const siteDescription =
  'Connect devices, collect telemetry, and roll out firmware with Floor, an open-source backend for connected products. Use hosted Floor or run it on your own server.';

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
