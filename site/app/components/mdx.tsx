import defaultMdxComponents from 'fumadocs-ui/mdx';
import {
  BookOpen,
  Code,
  Cpu,
  Database,
  Plug,
  Radio,
  Download,
  FileText,
  Hammer,
  KeyRound,
  MessageSquare,
  Rocket,
  Sparkles,
  SquareFunction,
  Terminal,
} from 'lucide-react';
import type { MDXComponents } from 'mdx/types';

export function getMDXComponents(components?: MDXComponents) {
  return {
    ...defaultMdxComponents,
    // Icons the pages use on cards. The pages live outside this app (site/docs), so they can't
    // import packages themselves; whatever they need comes from here.
    BookOpen,
    Code,
    Cpu,
    Database,
    Plug,
    Radio,
    Download,
    FileText,
    Hammer,
    KeyRound,
    MessageSquare,
    Rocket,
    Sparkles,
    SquareFunction,
    Terminal,
    ...components,
  } satisfies MDXComponents;
}

export const useMDXComponents = getMDXComponents;

declare global {
  type MDXProvidedComponents = ReturnType<typeof getMDXComponents>;
}
