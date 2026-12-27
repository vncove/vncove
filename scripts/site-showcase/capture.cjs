// Optional tooling, kept out of app dependencies. See site/README.md.
const { chromium } = require('playwright-core');
const { execFileSync } = require('node:child_process');
const assert = require('node:assert/strict');
const path = require('node:path');
const fs = require('node:fs');
const os = require('node:os');

const APP = 'http://localhost:1457/';
const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'vncove-showcase-'));

async function save(page, name) {
  await page.mouse.move(0, 0);
  await page.evaluate(async () => {
    document.activeElement?.blur();
    await document.fonts.ready;
    await Promise.all([...document.images].map((img) => img.decode()));
  });
  const png = path.join(temp, name + '.png');
  await page.screenshot({ path: png, animations: 'disabled' });
  const output = path.resolve(__dirname, '../../site', name + '.webp');
  execFileSync('cwebp', ['-quiet', '-q', '92', '-sharp_yuv', '-o', output, png]);
  console.log(output);
}

async function open(browser, theme, viewport) {
  const page = await browser.newPage({ viewport, deviceScaleFactor: 2 });
  await page.addInitScript((activeThemeId) => {
    localStorage.setItem('vncove-ui-prefs', JSON.stringify({
      state: { hasCompletedSetup: true, spoilerVersion: 1, spoilerAccess: { covers: true, routes: true, saves: true } }, version: 0,
    }));
    localStorage.setItem('vncove-theme', JSON.stringify({ state: { activeThemeId }, version: 0 }));
  }, theme);
  page.setDefaultTimeout(6000);
  return page;
}

async function capture(browser, theme) {
  const suffix = theme === 'midnight' ? '-dark' : '';
  const library = await open(browser, theme, { width: 1280, height: 840 });
  await library.goto(APP);
  await library.getByText('Currently reading', { exact: true }).waitFor();
  assert.equal(await library.locator('html').getAttribute('data-theme'), theme);
  assert.equal(await library.locator('.rail-mark').evaluate((img) => img.naturalWidth > 0), true);
  assert.equal(await library.locator('.setup-wizard-overlay').count(), 0);
  assert.equal(await library.evaluate(() => new Set([...document.images].filter((img) => img.src.includes('/site/art/covers/')).map((img) => img.src)).size), 8);
  await save(library, 'library' + suffix);
  await library.close();
}

(async () => {
  const browser = await chromium.launch({ channel: 'chrome' });
  try {
    await Promise.all(['artisan', 'midnight'].map((theme) => capture(browser, theme)));
  } finally {
    await browser.close();
    fs.rmSync(temp, { recursive: true });
  }
})();
