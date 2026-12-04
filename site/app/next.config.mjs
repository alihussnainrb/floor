import { fileURLToPath } from 'node:url';
import { createMDX } from 'fumadocs-mdx/next';

const withMDX = createMDX();

// Floor's docs are static files that floord serves at /docs (server.docs_dir): every page lives
// under app/docs, and Next's own assets are asked for under /docs/_next too.
/** @type {import('next').NextConfig} */
const config = {
  output: 'export',
  assetPrefix: '/docs',
  images: { unoptimized: true },
  reactStrictMode: true,
  // The pages are ../docs, outside this app; Turbopack only reads files under its root.
  turbopack: { root: fileURLToPath(new URL('..', import.meta.url)) },
};

export default withMDX(config);
