# VNCove website

Static HTML for GitHub Pages, with no trackers, third-party embeds or external requests. All paths are relative.

## Editing

- Page sources live in `site/src/`: `index.html` is the landing page and `docs/*.html` are the docs pages. Each source is an HTML fragment that starts with a `<!-- description: ... -->` comment.
- `scripts/build-site.mjs` wraps each fragment in the shared header, docs navigation, previous and next links, and footer, and writes `site/index.html` and `site/docs/*.html`. Commit the generated pages.
- Run `npm run site` after editing a source. `src/test/site.test.mjs` fails if a generated page is out of date, a relative link or `#anchor` is broken, or a page loads a third-party resource.
- To add a page, add it to `SECTIONS` in `scripts/build-site.mjs` and create `site/src/docs/<slug>.html`.
- Use `{{repo}}`, `{{issues}}`, `{{releases}}` and `{{newIssue}}` for GitHub links. If the repository or site address changes, change `repository` in `package.json` and `SITE_URL` in `scripts/build-site.mjs`, run `npm run site`, and update the links in the root Markdown files and `LICENSE`. `src/test/address.test.mjs` looks for the old personal address.
- Docs describe features as the app ships them. Check button labels against the source, and keep preview labels and limits until the [release checks](../docs/RELEASING.md) cover them. Where something may not work on a system or engine, say so.

## Search and link previews

The build also writes `sitemap.xml` and `robots.txt`, and gives each page a canonical link and preview tags from `SITE_URL`. Crawlers read `robots.txt` only at the root of a domain, so it takes effect once the site has its own domain. `social.jpg` is the 1200 × 630 preview image, cropped from the top of `library.webp`.

## Assets

The home page hero shows the full VNCove library (`library.webp` and `library-dark.webp`) using the eight fictional sample titles in `scripts/site-showcase/showcaseData.ts`. The screenshots use the browser build in both Folio and Afterglow at 2× resolution. Never capture a personal library.

1. Start the isolated showcase with `npx vite --config scripts/site-showcase/vite.config.ts --port 1457 --strictPort`. Keep Vite’s default public directory so the sidebar logo loads.
2. With Chrome and `cwebp` installed, install the optional driver outside the repo with `npm install --prefix ../vncove-capture playwright-core`.
3. From the repo root run `NODE_PATH=../vncove-capture/node_modules node scripts/site-showcase/capture.cjs`. It checks the logo, theme, setup state and library covers, and saves `site/library.webp` and `site/library-dark.webp`.
4. Inspect both themes, then run `npm run site`. Keep `SHOTS` in `scripts/build-site.mjs`, the capture script and the Pages staging list in sync.

Every game image the pages use needs an entry in `ART` in `scripts/build-site.mjs`, which also writes the [Art credits](docs/credits.html) page. The current demo uses eight fictional covers with photography from CC0 Poly Haven panoramas. Keep the source URL and photographer with each entry. Covers are 3:4 portraits, 720 × 960, to match the app’s cover frame.

Documentation icons are rendered from `src/components/Icons.tsx` at build time. Add each new guide slug to `scripts/site-icons.mjs` and use `{{icon:slug}}` in lists.

Before publishing creator-supplied artwork, verify its permission, scope and credit, and record its actual terms in the registry without inheriting the demo photographs’ CC0 label.

Figtree and Fraunces are local Latin variable fonts from the app’s installed Fontsource packages; keep `fonts.txt` alongside them. Run `npm run icons` from the repository root to refresh the icon assets.

## Publishing

1. In **Settings → Pages**, select **GitHub Actions** and restrict the `github-pages` deployment environment to `main`.
2. In **Actions**, run the `pages.yml` workflow from `main` (it only runs by hand). The staging allowlist copies the top-level assets and `site/docs/*.html`, and excludes this README, `site/src/`, app builds and `.git`.
3. Verify the deployed URL signed out, including full-size images, docs navigation on a phone, font credits and FAQ items.
4. To withdraw or roll back the site, use **Settings → Pages → Unpublish site** or re-dispatch from the desired commit on `main`.
