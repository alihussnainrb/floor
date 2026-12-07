import { loader } from 'fumadocs-core/source';
import { docsRoute } from './shared';
import { defineDocs } from 'fumadocs-mdx/macro';
import { metaSchema, pageSchema } from 'fumadocs-core/source/schema';

// The pages are site/docs; scripts/agent-docs.mjs writes the same pages as .md, llms.txt and
// pages.json (what floord's MCP docs search reads). site/docs/meta.json orders the sidebar.
const docs = defineDocs({
  dir: '../docs',
  docs: {
    schema: pageSchema,
  },
  meta: {
    schema: metaSchema,
  },
});

export const source = loader({
  baseUrl: docsRoute,
  source: docs.toFumadocsSource(),
  plugins: [],
});
