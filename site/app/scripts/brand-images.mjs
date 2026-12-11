// Writes the site's share and app images into public/: og.png (1200x630, the card links to
// usefloor.dev show on X, LinkedIn, Slack and the rest), apple-touch-icon.png (180x180) and
// icon-192.png / icon-512.png (the web manifest's icons). The PNGs are committed; run
// `node scripts/brand-images.mjs` again after changing the headline, the colours or the mark.
import { readFile, writeFile } from 'node:fs/promises';
import { createElement as h } from 'react';
import { ImageResponse } from 'next/og.js';

const here = (p) => new URL(p, import.meta.url);
const font = (file) => readFile(here(`../node_modules/geist/dist/fonts/${file}`));

// The landing page's palette (components/landing/landing.css).
const bg = '#0B0D10';
const line = '#15181D';
const text = '#F2F4F7';
const dim = '#5E6672';
const muted = '#8D95A0';
const signal = '#4CC38A';

// The Parquet mark (components/logo.tsx): four boards and the lit tile.
const boards =
  'M10 20.5C10 14.7 14.7 10 20.5 10L57 10C58.38 10 59.5 11.12 59.5 12.5L59.5 34C59.5 35.38 58.38 36.5 57 36.5L12.5 36.5C11.12 36.5 10 35.38 10 34ZM63.5 12.5C63.5 11.12 64.62 10 66 10L79.5 10C85.3 10 90 14.7 90 20.5L90 57C90 58.38 88.88 59.5 87.5 59.5L66 59.5C64.62 59.5 63.5 58.38 63.5 57ZM40.5 66C40.5 64.62 41.62 63.5 43 63.5L87.5 63.5C88.88 63.5 90 64.62 90 66L90 79.5C90 85.3 85.3 90 79.5 90L43 90C41.62 90 40.5 88.88 40.5 87.5ZM10 43C10 41.62 11.12 40.5 12.5 40.5L34 40.5C35.38 40.5 36.5 41.62 36.5 43L36.5 87.5C36.5 88.88 35.38 90 34 90L20.5 90C14.7 90 10 85.3 10 79.5Z';
const tile =
  'M40.5 43.5C40.5 41.84 41.84 40.5 43.5 40.5L56.5 40.5C58.16 40.5 59.5 41.84 59.5 43.5L59.5 56.5C59.5 58.16 58.16 59.5 56.5 59.5L43.5 59.5C41.84 59.5 40.5 58.16 40.5 56.5Z';
const svg = (s) => `data:image/svg+xml;base64,${Buffer.from(s).toString('base64')}`;
const mark = svg(
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="10 10 80 80"><path fill="${text}" d="${boards}"/><path fill="${signal}" d="${tile}"/></svg>`,
);

// The hero's backdrop: a 64px grid fading out from the top, under a soft green glow.
const backdrop = svg(`<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630">
  <defs>
    <pattern id="g" width="64" height="64" patternUnits="userSpaceOnUse" x="-1" y="-1">
      <path d="M64 0H0V64" fill="none" stroke="${line}" stroke-width="2"/>
    </pattern>
    <radialGradient id="fade" cx="0.5" cy="0.1" r="0.75">
      <stop offset="0.2" stop-color="#fff"/><stop offset="1" stop-color="#fff" stop-opacity="0"/>
    </radialGradient>
    <mask id="m"><rect width="1200" height="630" fill="url(#fade)"/></mask>
    <radialGradient id="glow" cx="0.5" cy="0" r="0.6">
      <stop offset="0" stop-color="${signal}" stop-opacity="0.16"/><stop offset="1" stop-color="${signal}" stop-opacity="0"/>
    </radialGradient>
  </defs>
  <rect width="1200" height="630" fill="${bg}"/>
  <rect width="1200" height="630" fill="url(#g)" mask="url(#m)"/>
  <rect width="1200" height="630" fill="url(#glow)"/>
</svg>`);

const check = svg(
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="${signal}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12 5 5 9-10"/></svg>`,
);

const fonts = [
  { name: 'Geist', data: await font('geist-sans/Geist-Regular.ttf'), weight: 400, style: 'normal' },
  { name: 'Geist', data: await font('geist-sans/Geist-SemiBold.ttf'), weight: 600, style: 'normal' },
  { name: 'Geist Mono', data: await font('geist-mono/GeistMono-Regular.ttf'), weight: 400, style: 'normal' },
];

const fine = (label) =>
  h('div', { style: { display: 'flex', alignItems: 'center', gap: 10 } }, h('img', { src: check, width: 22, height: 22 }), label);

const og = h(
  'div',
  {
    style: {
      width: '100%', height: '100%', display: 'flex', flexDirection: 'column', justifyContent: 'space-between',
      padding: '64px 72px', backgroundColor: bg, backgroundImage: `url(${backdrop})`, fontFamily: 'Geist', color: muted,
    },
  },
  h(
    'div',
    { style: { display: 'flex', alignItems: 'center', justifyContent: 'space-between' } },
    h(
      'div',
      { style: { display: 'flex', alignItems: 'center', gap: 16 } },
      h('img', { src: mark, width: 52, height: 52 }),
      h('div', { style: { fontSize: 40, fontWeight: 600, letterSpacing: '-0.02em', color: text } }, 'Floor'),
    ),
    h('div', { style: { fontFamily: 'Geist Mono', color: '#A2A9B3', fontSize: 24 } }, 'usefloor.dev'),
  ),
  h(
    'div',
    { style: { display: 'flex', flexDirection: 'column' } },
    h(
      'div',
      { style: { display: 'flex', flexDirection: 'column', fontSize: 82, lineHeight: 1.02, letterSpacing: '-0.045em', fontWeight: 600, color: text } },
      h('div', null, 'The floor your connected'),
      h('div', { style: { color: dim } }, 'products stand on.'),
    ),
    h(
      'div',
      { style: { marginTop: 30, maxWidth: 940, fontSize: 28, lineHeight: 1.45, color: '#A2A9B3' } },
      'Devices, telemetry, rules, firmware, users, a database and messages for every product you make.',
    ),
  ),
  h(
    'div',
    { style: { display: 'flex', alignItems: 'center', gap: 36, fontSize: 22, color: '#737B87' } },
    fine('Hosted, or on your own server'),
    fine('One Rust server and Postgres'),
    fine('Docs your AI tools can read'),
  ),
);

// The app icon: the mark on the landing page's ground, with room for iOS's rounded corners.
const icon = (size) =>
  h(
    'div',
    { style: { width: '100%', height: '100%', display: 'flex', alignItems: 'center', justifyContent: 'center', backgroundColor: bg } },
    h('img', { src: mark, width: Math.round(size * 0.62), height: Math.round(size * 0.62) }),
  );

const png = async (el, width, height) => Buffer.from(await new ImageResponse(el, { width, height, fonts }).arrayBuffer());

await writeFile(here('../public/og.png'), await png(og, 1200, 630));
await writeFile(here('../public/apple-touch-icon.png'), await png(icon(180), 180, 180));
await writeFile(here('../public/icon-192.png'), await png(icon(192), 192, 192));
await writeFile(here('../public/icon-512.png'), await png(icon(512), 512, 512));
console.log('wrote public/og.png, apple-touch-icon.png, icon-192.png, icon-512.png');
