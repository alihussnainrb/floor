// Writes the site's share and app images into public/: og.png (1200x630, the card links to
// usefloor.dev show on X, LinkedIn, Slack and the rest), apple-touch-icon.png (180x180) and
// icon-192.png / icon-512.png (the web manifest's icons). The PNGs are committed; run
// `node scripts/brand-images.mjs` again after changing the headline, the colours or the mark.
import { readFile, writeFile } from 'node:fs/promises';
import { createElement as h } from 'react';
import sharp from 'sharp';
import { ImageResponse } from 'next/og.js';

const here = (p) => new URL(p, import.meta.url);
const font = (file) => readFile(here(`../node_modules/geist/dist/fonts/${file}`));

// Keep installed app icons on their original dark ground.
const bg = '#0B0D10';
const text = '#F2F4F7';
const signal = '#4CC38A';

// The Parquet mark (components/logo.tsx): four boards and the lit tile.
const boards =
  'M10 20.5C10 14.7 14.7 10 20.5 10L57 10C58.38 10 59.5 11.12 59.5 12.5L59.5 34C59.5 35.38 58.38 36.5 57 36.5L12.5 36.5C11.12 36.5 10 35.38 10 34ZM63.5 12.5C63.5 11.12 64.62 10 66 10L79.5 10C85.3 10 90 14.7 90 20.5L90 57C90 58.38 88.88 59.5 87.5 59.5L66 59.5C64.62 59.5 63.5 58.38 63.5 57ZM40.5 66C40.5 64.62 41.62 63.5 43 63.5L87.5 63.5C88.88 63.5 90 64.62 90 66L90 79.5C90 85.3 85.3 90 79.5 90L43 90C41.62 90 40.5 88.88 40.5 87.5ZM10 43C10 41.62 11.12 40.5 12.5 40.5L34 40.5C35.38 40.5 36.5 41.62 36.5 43L36.5 87.5C36.5 88.88 35.38 90 34 90L20.5 90C14.7 90 10 85.3 10 79.5Z';
const tile =
  'M40.5 43.5C40.5 41.84 41.84 40.5 43.5 40.5L56.5 40.5C58.16 40.5 59.5 41.84 59.5 43.5L59.5 56.5C59.5 58.16 58.16 59.5 56.5 59.5L43.5 59.5C41.84 59.5 40.5 58.16 40.5 56.5Z';
const svg = (s) => `data:image/svg+xml;base64,${Buffer.from(s).toString('base64')}`;
const logo = (color) =>
  svg(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="10 10 80 80"><path fill="${color}" d="${boards}"/><path fill="${signal}" d="${tile}"/></svg>`,
  );

const mark = logo(text);
const fonts = [
  { name: 'Geist', data: await font('geist-sans/Geist-SemiBold.ttf'), weight: 600, style: 'normal' },
];

// Keep the headline in the same clear patch of sky as on the site.
const valley = await sharp(await readFile(here('../public/valley-day.webp')))
  .resize(1200, 630, { position: 'bottom' })
  .png()
  .toBuffer();
const og = h(
  'div',
  {
    style: {
      width: '100%',
      height: '100%',
      display: 'flex',
      flexDirection: 'column',
      alignItems: 'center',
      paddingTop: 44,
      fontFamily: 'Geist',
      fontWeight: 600,
      color: '#102132',
    },
  },
  h('img', {
    src: 'data:image/png;base64,' + valley.toString('base64'),
    width: 1200,
    height: 630,
    style: { position: 'absolute', top: 0, left: 0 },
  }),
  h(
    'div',
    { style: { display: 'flex', alignItems: 'center', gap: 10, fontSize: 38, letterSpacing: '-0.04em' } },
    h('img', { src: logo('#102132'), width: 36, height: 36 }),
    'Floor',
  ),
  h(
    'div',
    {
      style: {
        display: 'flex',
        marginTop: 22,
        fontSize: 75,
        lineHeight: 1.06,
        letterSpacing: '-0.055em',
      },
    },
    'One backend for',
  ),
  h(
    'div',
    { style: { display: 'flex', fontSize: 75, lineHeight: 1.06, letterSpacing: '-0.055em' } },
    'everything you build.',
  ),
);

// The app icon: the mark on the landing page's ground, with room for iOS's rounded corners.
const icon = (size) =>
  h(
    'div',
    {
      style: {
        width: '100%',
        height: '100%',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        backgroundColor: bg,
      },
    },
    h('img', { src: mark, width: Math.round(size * 0.62), height: Math.round(size * 0.62) }),
  );

const png = async (el, width, height) =>
  Buffer.from(await new ImageResponse(el, { width, height, fonts }).arrayBuffer());

await writeFile(
  here('../public/og.png'),
  await sharp(await png(og, 1200, 630))
    .png({ palette: true, quality: 96 })
    .toBuffer(),
);
await writeFile(here('../public/apple-touch-icon.png'), await png(icon(180), 180, 180));
await writeFile(here('../public/icon-192.png'), await png(icon(192), 192, 192));
await writeFile(here('../public/icon-512.png'), await png(icon(512), 512, 512));
console.log('wrote public/og.png, apple-touch-icon.png, icon-192.png, icon-512.png');
