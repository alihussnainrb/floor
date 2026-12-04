import { source } from '@/lib/source';
import { createFromSource } from 'fumadocs-core/search/server';

// The search index, written once at build time to out/docs/search.json.
export const revalidate = false;

export const { staticGET: GET } = createFromSource(source, {
  language: 'english',
});
