// The docs for agents, written into public/docs before `next build`, so Floor's site serves them
// as files next to the pages people read:
//
// - /docs/<path>.md (and /docs/index.md): each page as Markdown (MDX cards as a list, callouts
//   as quotes, other tags dropped);
// - /docs/llms.txt: every page with its link and description;
// - /docs/llms-full.txt: every page in one Markdown file;
// - /docs/pages.json: the same pages for floord, whose MCP docs search and read_doc read it.
//
// The pages are ../docs (site/docs); ../docs/meta.json orders them, as it orders the sidebar.

import { mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const root = join(app, '..', 'docs');
const out = join(app, 'public', 'docs');

function walk(dir, files = []) {
  for (const name of readdirSync(dir).sort()) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) walk(p, files);
    else if (/\.(md|mdx|json)$/.test(name)) files.push([relative(root, p).split(sep).join('/'), p]);
  }
  return files;
}

/** `---\ntitle: "…"\ndescription: "…"\n---\nbody` → the front matter and the body. */
function splitFront(text) {
  text = text.replace(/^﻿+/, '');
  const front = { title: '', description: '' };
  let rest;
  if (text.startsWith('---\n')) rest = text.slice(4);
  else if (text.startsWith('---\r\n')) rest = text.slice(5);
  else return [front, text];
  const end = rest.indexOf('\n---');
  if (end < 0) return [front, text];
  for (const line of rest.slice(0, end).split(/\r?\n/)) {
    const i = line.indexOf(':');
    if (i < 0) continue;
    let value = line.slice(i + 1).trim();
    if (value.startsWith('"')) {
      try {
        value = JSON.parse(value);
      } catch {
        value = '';
      }
    } else {
      value = value.replace(/^'+|'+$/g, '');
    }
    const key = line.slice(0, i).trim();
    if (key === 'title' || key === 'description') front[key] = value;
  }
  return [front, rest.slice(end + 4).replace(/^[\r\n]+/, '')];
}

function attr(tag, name) {
  const at = tag.indexOf(`${name}="`);
  if (at < 0) return '';
  const start = at + name.length + 2;
  const len = tag.slice(start).indexOf('"');
  return len < 0 ? '' : tag.slice(start, start + len);
}

/** An MDX page's body as plain Markdown, for agents and search. */
function mdxToMarkdown(body) {
  let out = '';
  let callout = false;
  let fenced = false;
  for (const line of body.trim().split(/\r?\n/)) {
    const t = line.trim();
    if (t.startsWith('```')) fenced = !fenced;
    if (fenced || t.startsWith('```')) {
      out += `${line}\n`;
      continue;
    }
    if (t.startsWith('import ') || t.startsWith('export ')) continue;
    if (t.startsWith('<Card ')) {
      // The opening tag ends at the first `>` outside quotes and `{…}` (an `icon={<Cpu />}` has its own).
      let depth = 0;
      let quoted = false;
      let end = -1;
      for (let i = 0; i < t.length; i++) {
        const c = t[i];
        if (c === '"' && depth === 0) quoted = !quoted;
        else if (c === '{' && !quoted) depth++;
        else if (c === '}' && !quoted) depth = Math.max(0, depth - 1);
        else if (c === '>' && !quoted && depth === 0) {
          end = i;
          break;
        }
      }
      const tag = end < 0 ? t : t.slice(0, end);
      let rest = end < 0 ? '' : t.slice(end + 1);
      while (rest.endsWith('</Card>')) rest = rest.slice(0, -'</Card>'.length);
      rest = rest.trim();
      const title = attr(tag, 'title');
      const href = attr(tag, 'href');
      out += rest && !tag.endsWith('/') ? `- [${title}](${href}): ${rest}\n` : `- [${title}](${href})\n`;
      continue;
    }
    if (t.startsWith('<Callout')) {
      callout = true;
      continue;
    }
    if (t === '</Callout>') {
      callout = false;
      out += '\n';
      continue;
    }
    // <Cards>, </Cards> and the like.
    if (t.startsWith('<') && t.endsWith('>') && !t.includes(' ')) continue;
    out += callout ? `> ${t}\n` : `${line}\n`;
  }
  // Collapse the blank lines the dropped tags leave.
  let tidy = '';
  let blank = 0;
  for (const line of out.split('\n').slice(0, -1)) {
    if (!line.trim()) {
      blank++;
      if (blank > 1) continue;
    } else {
      blank = 0;
    }
    tidy += `${line}\n`;
  }
  return tidy.trim();
}

const files = walk(root);
const meta = (() => {
  try {
    return JSON.parse(readFileSync(join(root, 'meta.json'), 'utf8'));
  } catch {
    return { pages: [] };
  }
})();
let nav = [];
for (const item of meta.pages ?? []) {
  const m = /^---(.*)---$/.exec(item);
  if (m) nav.push({ title: m[1], pages: [] });
  else if (nav.length && !item.startsWith('[') && !item.startsWith('...')) nav.at(-1).pages.push(item.replace(/^(\.\/)+/, ''));
}
const sectionOf = new Map(nav.flatMap((s) => s.pages.map((p) => [p, s.title])));

const pages = new Map();
for (const [file, abs] of files) {
  const m = /^(.*)\.(md|mdx)$/.exec(file);
  if (!m) continue;
  const path = m[1];
  const [front, rest] = splitFront(readFileSync(abs, 'utf8'));
  const body = m[2] === 'mdx' ? mdxToMarkdown(rest) : rest.trim();
  pages.set(path, {
    path,
    title: front.title || path.split('/').at(-1).replaceAll('-', ' '),
    description: front.description,
    section: sectionOf.get(path) ?? '',
    body,
  });
}
// Only pages that exist stay in the sidebar (a page still being written isn't a dead link).
nav = nav.map((s) => ({ title: s.title, pages: s.pages.filter((p) => pages.has(p)) })).filter((s) => s.pages.length);

const markdown = (p) => `# ${p.title}\n\n${p.description ? `> ${p.description}\n\n` : ''}${p.body}\n`;
const home = pages.get('index');
const ordered = nav.flatMap((s) => s.pages.map((p) => pages.get(p)));

let llms =
  '# Floor\n\n> An open platform for connected products: product backends in Rust (the `floor` crate), devices and MQTT, files, messages, sign-in, deploys. These are its public docs; every page is also Markdown at its URL plus `.md`.\n\n';
if (home) llms += `- [${home.title}](/docs/index.md): ${home.description}\n\n`;
for (const s of nav) {
  llms += `## ${s.title}\n\n`;
  for (const p of s.pages.map((p) => pages.get(p))) llms += `- [${p.title}](/docs/${p.path}.md): ${p.description}\n`;
  llms += '\n';
}

let full = '# Floor docs\n\n';
for (const p of [home, ...ordered].filter(Boolean)) full += `---\n\nSource: /docs/${p.path}\n\n${markdown(p)}\n`;

// A heading's anchor as Fumadocs makes it: lower case, letters, digits, `-` and `_` kept, each
// space a `-`, everything else dropped; a repeat gets -1, -2, …
function slug(text) {
  let s = '';
  for (const c of text.trim()) {
    if (/[\p{L}\p{N}_-]/u.test(c)) s += c.toLowerCase();
    else if (c === ' ') s += '-';
  }
  return s || 'section';
}

function anchors(body) {
  const ids = new Set();
  const used = new Map();
  let fenced = false;
  for (const line of body.split('\n')) {
    if (line.trim().startsWith('```')) fenced = !fenced;
    const m = !fenced && /^#{1,6}\s+(.*?)\s*$/.exec(line);
    if (!m) continue;
    let text = m[1];
    let id = null;
    const given = /\s*\{#([^}]+)\}$/.exec(text);
    if (given) {
      id = given[1];
      text = text.slice(0, given.index);
    }
    text = text
      .replace(/`([^`]*)`/g, '$1')
      .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
      .replace(/\*\*?([^*]+)\*\*?/g, '$1');
    const base = id ?? slug(text);
    const n = used.get(base) ?? 0;
    ids.add(n ? `${base}-${n}` : base);
    used.set(base, n + 1);
  }
  return ids;
}

// Every link between pages reaches a page, and its heading when it names one.
const anchorsOf = new Map([...pages.values()].map((p) => [p.path, anchors(p.body)]));
const broken = [];
for (const p of [home, ...ordered].filter(Boolean)) {
  let fenced = false;
  for (const line of p.body.split('\n')) {
    if (line.trim().startsWith('```')) fenced = !fenced;
    if (fenced) continue;
    for (const [, href] of line.matchAll(/\]\(((?:\/docs|#)[^)\s]*)\)/g)) {
      const [target, anchor] = href.split('#');
      let path;
      if (!target) path = p.path;
      else if (target === '/docs') path = 'index';
      else if (target.startsWith('/docs/')) path = target.slice(6).replace(/\/$/, '').replace(/\.md$/, '');
      else continue;
      if (path === 'llms.txt' || path === 'llms-full.txt') continue;
      if (!pages.has(path)) broken.push(`${p.path}: ${href}`);
      else if (anchor && !anchorsOf.get(path).has(anchor)) broken.push(`${p.path}: ${href} (no such heading)`);
    }
  }
}
if (broken.length) {
  console.error(`agent docs: broken links between pages:\n${broken.join('\n')}`);
  process.exit(1);
}

rmSync(out, { recursive: true, force: true });
const write = (path, text) => {
  mkdirSync(dirname(join(out, path)), { recursive: true });
  writeFileSync(join(out, path), text);
};
for (const p of pages.values()) write(`${p.path}.md`, markdown(p));
write('llms.txt', llms);
write('llms-full.txt', full);
write('pages.json', JSON.stringify({ sections: nav, pages: [...pages.values()] }));
console.log(`agent docs: ${pages.size} pages as Markdown, llms.txt, llms-full.txt and pages.json in public/docs`);
