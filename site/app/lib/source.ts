import { applyMdxPreset } from 'fumadocs-mdx/config';
import { rehypeCodeDefaultOptions } from 'fumadocs-core/mdx-plugins';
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
    mdxOptions: applyMdxPreset({
      rehypeCodeOptions: {
        transformers: [
          ...(rehypeCodeDefaultOptions.transformers ?? []),
          {
            name: 'floor:code-captions',
            pre(node) {
              const labels: Record<string, string> = {
                bash: 'Terminal',
                powershell: 'PowerShell',
                rust: 'Rust',
                ts: 'TypeScript',
                toml: 'TOML',
                http: 'HTTP',
                sql: 'SQL',
                c: 'C',
                yaml: 'YAML',
                json: 'JSON',
              };
              const label = labels[this.options.lang];
              if (label && !node.properties.title) node.properties.title = label;
            },
          },
        ],
      },
    }),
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
