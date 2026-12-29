// @vitest-environment node
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join, normalize } from 'node:path';
import { expect, test } from 'vitest';
import { PAGES, REPO, SITE_URL, buildAll, buildCrawlerFiles, pageUrl } from '../../scripts/build-site.mjs';

const pages = buildAll();

test('generated website pages match their sources', () => {
  const stale = [...pages, ...buildCrawlerFiles(pages)].filter(([path, html]) => !existsSync(path) || readFileSync(path, 'utf8') !== html);
  expect(stale.map(([path]) => path), 'run npm run site').toEqual([]);
});

test('website links point at pages, files and headings that exist', () => {
  const broken = [];
  for (const [path, html] of pages) {
    for (const [, href] of html.matchAll(/\b(?:href|src|srcset)="([^"]+)"/g)) {
      if (/^(?:https?:|mailto:)/.test(href)) continue;
      const [file, anchor] = href.split('#');
      const target = file ? normalize(join(dirname(path), file)) : path;
      if (!existsSync(target)) {
        broken.push(`${path}: ${href}`);
        continue;
      }
      if (anchor && target.endsWith('.html')) {
        const body = pages.get(target) ?? readFileSync(target, 'utf8');
        if (!body.includes(`id="${anchor}"`)) broken.push(`${path}: ${href}`);
      }
    }
  }
  expect(broken).toEqual([]);
});

test('website loads no third-party resources and every page is described', () => {
  for (const [path, html] of pages) {
    // A canonical link names the page's own address and loads nothing.
    const loaded = html.replace(`<link rel="canonical" href="${pageUrl(path)}">`, '');
    expect(loaded, path).not.toMatch(/<(?:script|img|link|iframe)\b[^>]*\b(?:src|srcset|href)="https?:/);
    expect(html, path).toMatch(/<meta name="description" content="[^"]{40,}">/);
    expect(html.match(/<h1\b/g), path).toHaveLength(1);
  }
  expect(PAGES.length).toBeGreaterThan(10);
});

test('every page can be found and previewed, and the crawler files are published', () => {
  const sitemap = buildCrawlerFiles(pages).get(join(siteRoot, 'sitemap.xml'));
  const workflow = readFileSync(join(siteRoot, '../.github/workflows/pages.yml'), 'utf8');
  for (const [path, html] of pages) {
    expect(html, path).toContain(`<link rel="canonical" href="${pageUrl(path)}">`);
    expect(html, path).toContain(`<meta property="og:image" content="${SITE_URL}social.jpg">`);
    expect(sitemap).toContain(`<loc>${pageUrl(path)}</loc>`);
  }
  expect(pageUrl(join(siteRoot, 'index.html'))).toBe(SITE_URL);
  expect(existsSync(join(siteRoot, 'social.jpg'))).toBe(true);
  expect(readFileSync(join(siteRoot, 'indexnow.txt'), 'utf8')).toMatch(/^[a-f0-9]{32}$/);
  const staged = workflow.match(/for file in (index\.html .+); do/)[1].split(' ');
  expect(staged).toEqual(expect.arrayContaining(['sitemap.xml', 'robots.txt', 'BingSiteAuth.xml', 'indexnow.txt', 'google79100d61a00a4a42.html', 'social.jpg']));
});

import { ART, SHOTS } from '../../scripts/build-site.mjs';
import { fileURLToPath } from 'node:url';

const siteRoot = join(dirname(fileURLToPath(import.meta.url)), '../../site');
const artFiles = new Set(Object.values(ART).map((a) => a.file));

test('every image in the site has an ART entry', () => {
  const uncredited = [];
  for (const [path, html] of pages) {
    for (const [, src] of html.matchAll(/<img[^>]*\bsrc="([^"]+)"/g)) {
      const rel = normalize(join(dirname(path), src)).slice(normalize(siteRoot).length + 1);
      if (rel.startsWith('art/') && !artFiles.has(rel)) uncredited.push(`${path}: ${src}`);
    }
  }
  expect(uncredited).toEqual([]);
});

test('ART files exist and are at most 1600px wide', () => {
  for (const [key, art] of Object.entries(ART)) {
    expect(existsSync(join(siteRoot, art.file)), key).toBe(true);
    expect(art.width, key).toBeLessThanOrEqual(1600);
    expect(['CC0'], key).toContain(art.license);
    expect(art.alt.length, key).toBeGreaterThan(10);
  }
});

test('credits lists every ART entry', () => {
  const credits = pages.get(join(siteRoot, 'docs', 'credits.html'));
  expect(credits).toBeDefined();
  for (const [key, art] of Object.entries(ART)) expect(credits, key).toContain(art.source);
});

function tokens(css, selector) {
  const start = css.indexOf(selector);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  const body = css.slice(css.indexOf('{', start) + 1, css.indexOf('}', start));
  return Object.fromEntries([...body.matchAll(/--([\w-]+):\s*([^;]+);/g)].map(([, k, v]) => [k, v.trim()]));
}

test('site colour tokens match the app themes', () => {
  const app = readFileSync(join(siteRoot, '../src/index.css'), 'utf8');
  const site = readFileSync(join(siteRoot, 'site.css'), 'utf8');
  const names = ['wall', 'paper', 'paper-raised', 'ink', 'ink-soft', 'ink-faint', 'accent', 'accent-soft', 'shelf'];
  const pick = (t) => Object.fromEntries(names.map((n) => [n, t[n]]));
  expect(pick(tokens(site, ':root'))).toEqual(pick(tokens(app, ':root')));
  const darkStart = site.indexOf('@media (prefers-color-scheme: dark)');
  expect(darkStart).toBeGreaterThanOrEqual(0);
  expect(pick(tokens(site.slice(darkStart), ':root'))).toEqual(pick(tokens(app, 'html[data-theme="midnight"]')));
});

test('no template patterns', () => {
  for (const [path, html] of pages) {
    expect(html, path).not.toMatch(/class="(?:button|cards|eyebrow)\b/);
  }
  const home = pages.get(join(siteRoot, 'index.html'));
  expect(home).toContain('<a href="./docs/install.html">Download VNCove</a>');
  expect(home).toContain('<a href="#features">See what it does</a>');
});

test('the home page shows every configured screenshot and publishes it', () => {
  const home = pages.get(join(siteRoot, 'index.html'));
  const workflow = readFileSync(join(siteRoot, '../.github/workflows/pages.yml'), 'utf8');
  const shown = [...home.matchAll(/class="shot" href="\.\/([\w-]+)\.webp"/g)].map((m) => m[1]);
  expect(shown).toEqual(Object.keys(SHOTS));
  expect(new Set(workflow.match(/for shot in (.+); do/)[1].split(' '))).toEqual(new Set(shown));
  for (const key of shown) {
    for (const suffix of ['', '-dark']) {
      expect(home).toContain(`"./${key}${suffix}.webp"`);
      const data = readFileSync(join(siteRoot, `${key}${suffix}.webp`));
      expect(data.toString('ascii', 8, 16)).toBe('WEBPVP8 ');
      // Twice the width it is shown at, so the app's text stays sharp.
      expect(data.readUInt16LE(26), key + suffix).toBeGreaterThanOrEqual(1000);
    }
  }
});

test('showcase data uses only credited covers', async () => {
  const { MOCK_GAMES } = await import('../../scripts/site-showcase/showcaseData');
  const covers = new Set(Object.values(ART).map((a) => a.file.split('/').pop()));
  const used = MOCK_GAMES.filter((g) => g.cover_image).map((g) => g.cover_image.split('/').pop());
  expect(used).toHaveLength(8);
  for (const file of used) expect(covers, file).toContain(file);
});

test('site/art holds exactly the ART files, all JPEG', async () => {
  const { readdirSync } = await import('node:fs');
  const walk = (dir) => readdirSync(join(siteRoot, dir), { withFileTypes: true })
    .flatMap((e) => (e.isDirectory() ? walk(`${dir}/${e.name}`) : [`${dir}/${e.name}`]));
  const onDisk = walk('art').filter((f) => !f.split('/').pop().startsWith('.')).sort();
  expect(onDisk).toEqual([...artFiles].sort());
  for (const file of artFiles) expect(file, 'pages.yml stages only .jpg art').toMatch(/\.jpg$/);
});

test('every demo image credits its photographer and identifies the samples as fictional', () => {
  const credits = pages.get(join(siteRoot, 'docs', 'credits.html'));
  expect(credits).toContain('fictional examples');
  for (const art of Object.values(ART)) {
    expect(credits).toContain(art.file);
    expect(credits).toContain(art.artist);
  }
});

test('header focus ring stays visible on the dark header', () => {
  const css = readFileSync(join(siteRoot, 'site.css'), 'utf8');
  expect(css).toMatch(/\.site-header :focus-visible\s*\{[^}]*outline-color:\s*#ff9581/);
});

test('the hero shows the library screenshot and every art entry is a cover', () => {
  const landing = pages.get(join(siteRoot, 'index.html'));
  const hero = landing.slice(landing.indexOf('class="wrap hero"'), landing.indexOf('<section'));
  expect(hero).toMatch(/<img[^>]*src="\.\/library\.webp"/);
  expect(hero).toContain('srcset="./library-dark.webp"');
  const prints = Object.entries(ART).filter(([, a]) => !a.file.startsWith('art/covers/')).map(([k]) => k);
  expect(prints).toEqual([]);
});

test('docs and guide links use decorative app SVGs, reserving game images for credits', () => {
  for (const [path, html] of pages) {
    if (dirname(path) !== siteRoot) {
      expect(html).toMatch(/class="topic-heading">\s*<svg[^>]+class="topic-icon" aria-hidden="true"/);
      if (path !== join(siteRoot, 'docs', 'credits.html')) expect(html).not.toContain('art/covers/');
    }
    for (const [, list] of html.matchAll(/<ul class="shelf-list">([\s\S]*?)<\/ul>/g)) {
      expect(list).not.toContain('<img');
      expect(list.match(/<svg /g)?.length).toBe(list.match(/<li>/g)?.length);
    }
  }
});

test('settings guide names the selectable themes', () => {
  const guide = readFileSync('site/docs/settings.html', 'utf8');
  for (const theme of ['Folio', 'Afterglow', 'Sakura']) expect(guide).toContain(theme);
});

test('shortcut guide distinguishes macOS window commands from dismissing Help', () => {
  const guide = readFileSync('site/docs/shortcuts.html', 'utf8');
  for (const key of ['W', 'Q']) expect(guide).toMatch(new RegExp(`<kbd>${key}</kbd>.*macOS only`));
  expect(guide).toMatch(/<kbd>Esc<\/kbd>.*Close Help/);
});

test('install page links directly to the current release downloads', () => {
  const { version } = JSON.parse(readFileSync('package.json', 'utf8'));
  const guide = readFileSync('site/docs/install.html', 'utf8');
  const base = `${REPO}/releases/download/v${version}`;
  for (const file of [
    `VNCove_${version}_aarch64.dmg`,
    `VNCove_${version}_x64.dmg`,
    `VNCove_${version}_x64-setup.exe`,
    `VNCove_${version}_amd64.deb`,
    `VNCove-${version}-1.x86_64.rpm`,
    'SHA256SUMS.txt',
  ]) {
    expect(guide).toContain(`href="${base}/${file}"`);
  }
});

test('README links to all five installers of the version it names', () => {
  const readme = readFileSync('README.md', 'utf8');
  const version = readme.match(/VNCove (\d+\.\d+\.\d+) is a free public beta/)?.[1];
  expect(version).toBeTruthy();
  const links = [...readme.matchAll(/\((https:[^)]*\/releases\/download\/[^)]*)\)/g)].map((match) => match[1]);
  const base = `${REPO}/releases/download/v${version}`;
  expect(links.sort()).toEqual([
    `${base}/VNCove-${version}-1.x86_64.rpm`,
    `${base}/VNCove_${version}_aarch64.dmg`,
    `${base}/VNCove_${version}_amd64.deb`,
    `${base}/VNCove_${version}_x64-setup.exe`,
    `${base}/VNCove_${version}_x64.dmg`,
  ].sort());
  expect(readme).toContain(`${REPO}/releases/tag/v${version}`);
});
