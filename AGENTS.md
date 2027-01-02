# VNCove development notes

See [Contributing](CONTRIBUTING.md) for setup, checks and review.

## App icons

Icons are SVG components in `src/components/Icons.tsx`: reuse one or add one there. A shape may be drawn for VNCove or taken from [Feather](https://github.com/feathericons/feather) (MIT) or [Lucide](https://github.com/lucide-icons/lucide) (ISC). Say which in the comment at the top of that file, and keep both license texts in `scripts/licenses/icons.txt`, which ships in the app's third-party notices and on the site's credits page. Never use emoji, Unicode symbols as icons, icon fonts, or any other icon set. Keep native select options text-only. Hide decorative SVGs from assistive technology and give icon-only controls an accessible name. Preserve imported game content and user text unchanged.

Run `npx vitest run src/test/icons.test.mjs` for the automated source audit. Review new SVG artwork and dependencies for licensing during code review.

## No rules for one title

Nothing in VNCove is written for one title, creator, character or save folder: no match arms, word lists, folder names or addresses. Write the general rule that any game with the same structure gets, or leave the feature off. Tests and comments use made-up names. Name a real title only where the docs report what was tried. `src/test/titles.test.mjs` catches a short list of real titles and creator accounts, and itch.io game addresses. It cannot catch a name that is not on its list, so check for one in review.

## Where things are

```
vncove/
├── docs/
│   ├── ENGINE_MODULES.md         # Engine adapters: known gaps, how to add one
│   ├── THREAT_MODEL.md           # What the sandbox blocks and what it doesn't
│   ├── TELEMETRY.md              # Opt-in crash reports and usage counts
│   ├── SPOILERS.md               # What the spoiler controls hide, and their limits
│   ├── UI_WORKFLOW_MAP.md        # Routes, tabs and modals
│   ├── ROADMAP.md                # What may come next
│   └── RELEASING.md              # Checks before a release
├── site/                         # Website and user guides; see site/README.md
├── src/                          # Frontend (React 19, TypeScript, Vite)
│   ├── components/               # Shared UI (GameCard, ImportModal, RoutesPanel, Lightbox, ...)
│   ├── pages/                    # One file per route (Library, GameDetail, ArtShelf, Journal, ...)
│   ├── stores/                   # Zustand stores
│   ├── hooks/useTauri.ts         # IPC wrappers, with mock fallbacks outside Tauri
│   ├── data/mockData.ts          # Mock data used by tests and the browser build
│   ├── utils/                    # Pure helpers (engine, art classification, reading velocity, ...)
│   └── types.ts                  # Shared frontend types, mirroring the Rust models
├── src-tauri/src/                # Backend (Rust, Tauri 2)
│   ├── lib.rs                    # Tauri command declarations and app setup
│   ├── cores/                    # Engine adapters: renpy, godot, unity, placeholder, host, registry
│   ├── containment/              # The sandbox on macOS, Windows and Linux
│   ├── launch_plan.rs            # Everything decided before a game starts
│   ├── game_files.rs             # The only way to touch files a game controls
│   ├── private_copy.rs           # Private copies for games that change their own files
│   ├── db/                       # SQLite schema, migrations and queries
│   ├── saves/                    # Save discovery, history, backup, restore and Spark sync
│   ├── scanner/                  # Import, ZIP inspection and title extraction
│   ├── art/, music/, cast.rs     # Art Shelf, Music Shelf and cast data
│   ├── sandbox/, security/       # Per-title sandbox folders, package pre-scan and approvals
│   ├── telemetry/                # Opt-in reports
│   ├── renpy_sdk/, updates/, vndb/, services/
│   └── engine/                   # Engine ID enum
└── scripts/
    ├── verify-all.mjs            # What npm run test:verify runs
    ├── check-spark-sync.mjs      # What npm run check:spark runs
    ├── build-site.mjs            # Builds the website from site/src
    ├── generate-notices.mjs      # Collects third-party license notices
    └── generate-icons.mjs        # Regenerates the app icons
```

## Engine adapters

Engine-specific logic lives in adapters under `src-tauri/src/cores/` that implement the `EngineCore` trait in `src-tauri/src/cores/mod.rs`. Shared library and reader code consumes `CoreCapabilities` flags and normalized results, and the frontend shows a control only when its capability flag is set.

- Keep parsing, save identity, resume semantics and runtime selection inside the adapter.
- Add a new feature as a trait method with a default that leaves it disabled for existing adapters, plus a capability flag.
- Mirror every new flag in `src/types.ts` and `src/utils/engine.ts`.

The [engine guide](docs/ENGINE_MODULES.md) has the trait, what each adapter does, and steps for adding an engine or a capability.

## Ren'Py launch and rehosting

VNCove can run a Windows Ren'Py build on macOS without Wine by rehosting it on a registered Ren'Py SDK:

- `cores::renpy::runtime::match_runtime` picks the registered SDK with the same major version as the game and the closest minor one. Ren'Py 7 and 8 are never exchanged automatically, and a title never moves by itself to an older SDK of its series than it last ran on (`last_sdk`).
- `cores::renpy::launch::launch_or_wine` tries, in order:
  1. The pinned runtime.
  2. The bundled native launcher (`.app`, `renpy.sh`).
  3. A host Ren'Py SDK, for a Windows-only build on macOS.
  4. The project root inside `.app/Contents/Resources/autorun/` through the host launcher, for a macOS-only build on Windows.
  5. Wine or CrossOver.

## Spark save sync

Spark is a separate app that plays Ren'Py games on iPhone and iPad. VNCove syncs saves with it through iCloud Drive. The app offers this on macOS only, as a preview.

- `find_spark_saves_roots` in `src-tauri/src/saves/spark_sync.rs` looks for Spark's folder under `~/Library/Mobile Documents/`: first Spark's own container (`iCloud~com~ai~devl~Spark/Documents/Saves`), then `Spark`, `Spark - Ren'Py Novels` and `RenPy` in `com~apple~CloudDocs`.
- Sync compares slots by timestamp. When one side replaces the other, the replaced file is kept as `.conflict_local_<timestamp>` or `.conflict_spark_<timestamp>`. Slots with equal times and different contents are left for the reader to compare.
- After changing sync, run `npm run check:spark`. The [release checks](docs/RELEASING.md#spark-sync) say when a real iPhone is needed too.
