#!/usr/bin/env node
// Builds the static VNCove website in site/ from the page sources in site/src/.
//
//   node scripts/build-site.mjs          write the pages, sitemap.xml and robots.txt
//   node scripts/build-site.mjs --check  exit 1 if a generated page is out of date
//
// Page sources are HTML fragments. The layout, navigation and the repository
// links come from here, so moving the repository means editing `repository` in
// package.json and SITE_URL below, then running `npm run site`.
import { topicIcon } from './site-icons.mjs';
import { readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs';
import { dirname, join, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const packageJson = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
/** The app's own links read the same field. */
export const REPO = packageJson.repository.url.replace(/\.git$/, '');

/** Public address of the site, with a trailing slash. Canonical links, link previews and the sitemap use it. */
export const SITE_URL = 'https://vncove.github.io/vncove/';

/** VNCove's public contact address. Bugs go to GitHub issues. */
export const CONTACT = 'hellovncove@gmail.com';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const siteDir = join(root, 'site');
const srcDir = join(siteDir, 'src');

/** Docs navigation, in reading order. Each slug has a source in site/src/docs/. */
export const SECTIONS = [
  {
    title: 'Start here',
    pages: [
      { slug: 'index', title: 'Documentation', nav: 'Overview' },
      { slug: 'install', title: 'Download and install' },
      { slug: 'first-library', title: 'Tutorial: put your visual novels in one library', nav: 'Your first library' },
    ],
  },
  {
    title: 'Tutorials',
    pages: [
      { slug: 'renpy-on-mac', title: 'Tutorial: play Windows Ren’Py games on a Mac without Wine', nav: 'Windows Ren’Py games on a Mac' },
      { slug: 'backup-before-a-choice', title: 'Tutorial: back up before a big choice', nav: 'Back up before a choice' },
      { slug: 'chapter-updates', title: 'Tutorial: follow a game released in chapters', nav: 'Follow chapter releases' },
      { slug: 'move-computers', title: 'Tutorial: move visual novel saves to another computer', nav: 'Move to another computer' },
    ],
  },
  {
    title: 'Feature guides',
    pages: [
      { slug: 'library', title: 'Library and collections' },
      { slug: 'game-page', title: 'The game page' },
      { slug: 'routes-and-journal', title: 'Routes, journal and reading history', nav: 'Routes and journal' },
      { slug: 'save-manager', title: 'Save Manager' },
      { slug: 'spark-sync', title: 'Spark save sync (preview)', nav: 'Spark save sync' },
      { slug: 'reading-tools', title: 'Art Shelf, Music Shelf and translation', nav: 'Art, music and translation' },
      { slug: 'settings', title: 'Settings' },
    ],
  },
  {
    title: 'Reference',
    pages: [
      { slug: 'engines', title: 'Engine compatibility' },
      { slug: 'renpy-saves', title: 'Where Ren’Py save files are on Windows, Mac and Linux', nav: 'Ren’Py save locations' },
      { slug: 'shortcuts', title: 'Keyboard shortcuts' },
      { slug: 'privacy', title: 'Privacy and network access' },
      { slug: 'troubleshooting', title: 'Troubleshooting' },
      { slug: 'contributing', title: 'Contribute and build from source', nav: 'Contribute' },
      { slug: 'license', title: 'License' },
      { slug: 'developers', title: 'For visual novel developers' },
      { slug: 'credits', title: 'Art credits' },
    ],
  },
];

export const PAGES = SECTIONS.flatMap((s) => s.pages.map((p) => ({ ...p, section: s.title })));


// Fictional demo covers only. Each source is a Poly Haven panorama, not a preview image.
const demo = (key, title, photo, artist) => ({
  file: `art/covers/${key}.jpg`, title, artist, source: `https://polyhaven.com/a/${photo}`,
  license: 'CC0', width: 720, height: 960,
  alt: `${title} demo cover`,
});

export const ART = {
  'cover-lagoon': demo('lagoon', 'Letters from the Lagoon', 'venice_sunset', 'Greg Zaal'),
  'cover-august': demo('august', 'All Through August', 'autumn_field', 'Sergej Majboroda'),
  'cover-signal': demo('signal', 'Late Signal', 'shanghai_bund', 'Greg Zaal'),
  'cover-sound': demo('sound', 'Across the Sound', 'small_harbor_01', 'Greg Zaal'),
  'cover-winter': demo('winter', 'A Quiet Winter', 'snowy_forest_path_01', 'Oliksiy Yakovlyev'),
  'cover-platform': demo('platform', 'Platform Seven', 'dresden_station_night', 'Greg Zaal'),
  'cover-hollow': demo('hollow', 'Hollow Wood', 'dark_autumn_forest', 'Dimitrios Savva and Greg Zaal'),
  'cover-table': demo('table', 'Table for Two', 'comfy_cafe', 'Sergej Majboroda'),
};

function credit(a) {
  return `<cite>${a.title}</cite> · <a href="${a.source}">Photography by ${a.artist}</a> · <a href="https://polyhaven.com/license">${a.license}</a>`;
}

function creditsTable() {
  const rows = Object.values(ART)
    .filter((a, i, all) => all.findIndex((b) => b.file === a.file) === i)
    .map((a) => `          <tr><td><img class="thumb" src="../${a.file}" width="${a.width}" height="${a.height}" alt="" loading="lazy"></td><td>${credit(a)}</td><td><code>${a.file}</code></td></tr>`)
    .join('\n');
  return `<table class="credits">\n        <thead><tr><th scope="col">Image</th><th scope="col">Credit</th><th scope="col">File</th></tr></thead>\n        <tbody>\n${rows}\n        </tbody>\n      </table>`;
}

const TOKENS = {
  '{{repo}}': REPO,
  '{{issues}}': `${REPO}/issues`,
  '{{releases}}': `${REPO}/releases`,
  '{{newIssue}}': `${REPO}/issues/new/choose`,
  '{{contact}}': CONTACT,
  '{{version}}': packageJson.version,
  '{{downloadBase}}': `${REPO}/releases/download/v${packageJson.version}`,
};

// Home page screenshot, captured by scripts/site-showcase/capture.cjs.
export const SHOTS = {
  library: 'The VNCove library with three games in progress, three finished, one on hold and one unread.',
};

/** Lossy WebP stores its frame size after the VP8 start code. */
export function webpSize(file) {
  const data = readFileSync(join(siteDir, file));
  if (data.toString('ascii', 8, 16) !== 'WEBPVP8 ') throw new Error(`${file} is not a lossy WebP`);
  return `width="${data.readUInt16LE(26) & 0x3fff}" height="${data.readUInt16LE(28) & 0x3fff}"`;
}

function shot(key) {
  if (!SHOTS[key]) throw new Error(`Unknown screenshot ${key}`);
  const dark = '(prefers-color-scheme: dark)';
  return `<a class="shot" href="./${key}.webp"><picture>
            <source media="${dark}" srcset="./${key}-dark.webp">
            <img src="./${key}.webp" ${webpSize(`${key}.webp`)} alt="${escapeAttr(SHOTS[key])} Open full size." fetchpriority="high">
          </picture></a>`;
}

function fill(text, prefix = './') {
  text = text
    .replace(/\{\{icon:([\w-]+)\}\}/g, (_, slug) => topicIcon(slug))
    .replace(/\{\{shot:([\w-]+)\}\}/g, (_, key) => shot(key))
    .replace(/\{\{creditsTable\}\}/g, () => creditsTable());
  return text.replace(/\{\{\w+\}\}/g, (token) => {
    if (!(token in TOKENS)) throw new Error(`Unknown token ${token}`);
    return TOKENS[token];
  });
}

/** Splits an optional leading `<!-- description: ... -->` comment from a fragment. */
function readSource(path) {
  const raw = readFileSync(path, 'utf8');
  const match = raw.match(/^<!--\s*description:\s*([\s\S]*?)-->\s*/);
  if (!match) throw new Error(`${path} needs a leading <!-- description: ... --> comment`);
  return { description: match[1].trim().replace(/\s+/g, ' '), body: raw.slice(match[0].length).trimEnd() };
}

function escapeAttr(text) {
  return text.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;');
}

function header(prefix, current) {
  const link = (href, label, key) =>
    `<a href="${href}"${current === key ? ' aria-current="page"' : ''}>${label}</a>`;
  return `  <a class="skip" href="#content">Skip to content</a>
  <header class="site-header">
    <a class="brand" href="${prefix}index.html"><img src="${prefix}vncove.svg" width="40" height="35" alt="">VNCove</a>
    <nav aria-label="Main">${link(`${prefix}docs/index.html`, 'Docs', 'docs')}${link(`${prefix}docs/install.html`, 'Download', 'install')}${link(`${prefix}docs/troubleshooting.html`, 'Help', 'help')}<a href="${REPO}">Source</a></nav>
  </header>`;
}

function footer(prefix) {
  return `  <footer class="site-footer">
    <span>VNCove · Free for noncommercial use under the <a href="${prefix}docs/license.html">PolyForm Noncommercial License</a>. Independent of game publishers, Ren’Py and VNDB.</span>
    <a href="${prefix}docs/developers.html">For developers</a><a href="${prefix}docs/credits.html">Art credits</a><a href="${prefix}docs/privacy.html">Privacy</a><a href="mailto:${CONTACT}">Contact</a><a href="${prefix}fonts.txt">Font credits</a><a href="#top">Back to top</a>
  </footer>`;
}

/** Address of a generated page. Index pages use their folder, so each page has one address. */
export function pageUrl(path) {
  return SITE_URL + relative(siteDir, path).split(sep).join('/').replace(/(^|\/)index\.html$/, '$1');
}

function page({ path, prefix, title, description, current, bodyClass, main }) {
  const url = pageUrl(path);
  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="description" content="${escapeAttr(description)}">
  <title>${title}</title>
  <link rel="canonical" href="${url}">
  <meta property="og:type" content="website">
  <meta property="og:site_name" content="VNCove">
  <meta property="og:title" content="${escapeAttr(title)}">
  <meta property="og:description" content="${escapeAttr(description)}">
  <meta property="og:url" content="${url}">
  <meta property="og:image" content="${SITE_URL}social.jpg">
  <meta property="og:image:width" content="1200">
  <meta property="og:image:height" content="630">
  <meta property="og:image:alt" content="${escapeAttr(SHOTS.library)}">
  <meta name="twitter:card" content="summary_large_image">
  <link rel="icon" href="${prefix}favicon.svg" type="image/svg+xml">
  <link rel="stylesheet" href="${prefix}site.css">
</head>
<body id="top"${bodyClass ? ` class="${bodyClass}"` : ''}>
<!-- Generated by scripts/build-site.mjs from site/src/. Edit the source, then run npm run site. -->
${header(prefix, current)}
${main}
${footer(prefix)}
</body>
</html>
`;
}

function docsNav(currentSlug) {
  const groups = SECTIONS.map((s) => {
    const items = s.pages
      .map((p) => {
        const label = p.nav ?? p.title;
        const attr = p.slug === currentSlug ? ' aria-current="page"' : '';
        return `        <li><a href="${p.slug}.html"${attr}>${label}</a></li>`;
      })
      .join('\n');
    return `      <h2>${s.title}</h2>\n      <ul>\n${items}\n      </ul>`;
  });
  return `    <nav class="docs-nav" aria-label="Documentation">\n${groups.join('\n')}\n    </nav>`;
}

function pager(index) {
  const prev = PAGES[index - 1];
  const next = PAGES[index + 1];
  const cell = (p, rel, label) =>
    p ? `<a rel="${rel}" href="${p.slug}.html"><span>${label}</span>${p.nav ?? p.title}</a>` : '<span></span>';
  return `      <nav class="pager" aria-label="Previous and next page">${cell(prev, 'prev', 'Previous')}${cell(next, 'next', 'Next')}</nav>`;
}

export function buildAll() {
  const out = new Map();

  const home = readSource(join(srcDir, 'index.html'));
  out.set(
    join(siteDir, 'index.html'),
    page({
      path: join(siteDir, 'index.html'),
      prefix: './',
      title: 'VNCove · Visual novel library for Windows, Mac and Linux',
      description: home.description,
      current: 'home',
      main: `  <main id="content">\n${fill(home.body, './')}\n  </main>`,
    }),
  );

  PAGES.forEach((p, i) => {
    const src = readSource(join(srcDir, 'docs', `${p.slug}.html`));
    const current = p.slug === 'install' ? 'install' : p.slug === 'troubleshooting' ? 'help' : 'docs';
    const main = `  <div class="docs">
${docsNav(p.slug)}
    <main id="content" class="docs-main">
      <header class="topic-heading">
        ${topicIcon(p.slug)}
        <div><p class="section-name">${p.section}</p><h1>${p.title}</h1></div>
      </header>
${fill(src.body, '../')}
${pager(i)}
    </main>
  </div>`;
    out.set(
      join(siteDir, 'docs', `${p.slug}.html`),
      page({
        path: join(siteDir, 'docs', `${p.slug}.html`),
        prefix: '../',
        title: `${p.title.replace(/^Tutorial: (.)/, (_, first) => first.toUpperCase())} · VNCove docs`,
        description: src.description,
        current,
        bodyClass: 'docs-page',
        main,
      }),
    );
  });
  return out;
}

/** Files for search engines and AI crawlers. Crawlers read robots.txt only at the root of a domain. */
export function buildCrawlerFiles(pages = buildAll()) {
  const urls = [...pages.keys()].map((path) => `  <url><loc>${pageUrl(path)}</loc></url>`).join('\n');
  return new Map([
    [join(siteDir, 'sitemap.xml'), `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls}\n</urlset>\n`],
    [join(siteDir, 'robots.txt'), `User-agent: *\nAllow: /\n\nSitemap: ${SITE_URL}sitemap.xml\n`],
  ]);
}

function run() {
  const check = process.argv.includes('--check');
  const stale = [];
  const pages = buildAll();
  for (const [path, html] of [...pages, ...buildCrawlerFiles(pages)]) {
    const current = existsSync(path) ? readFileSync(path, 'utf8') : null;
    if (current === html) continue;
    if (check) stale.push(path);
    else {
      mkdirSync(dirname(path), { recursive: true });
      writeFileSync(path, html);
    }
  }
  if (stale.length) {
    console.error(`Out of date, run npm run site:\n${stale.map((p) => `  ${p}`).join('\n')}`);
    process.exit(1);
  }
  if (!check) console.log('Site built.');
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) run();
