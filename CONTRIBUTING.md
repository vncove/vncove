# Contributing to VNCove

VNCove welcomes code, documentation, accessibility fixes and compatibility reports. Check [existing issues](https://github.com/vncove/vncove/issues) first. For a new reader feature, [describe the reading workflow](https://github.com/vncove/vncove/issues/new?template=feature_request.yml) and how to tell the change works.

## Add an engine

1. [Propose the engine](https://github.com/vncove/vncove/issues/new?template=engine.yml). Start with one package format and OS. Detection alone is a useful first PR.
2. Read the [adapter guide](docs/ENGINE_MODULES.md#4-how-to-create-a-new-engine-module) and [sample contract test](src-tauri/tests/sample_adapter_contract.rs). Adapters are compiled into VNCove, not downloaded plugins.
3. Keep detection, runtime choice and save ownership in the adapter. Register the engine in Rust and mirror its ID and capabilities in TypeScript. Leave unverified features disabled.
4. Test a positive example and a similar package that must not match. For save support, prove an unrelated title's files stay untouched. Use synthetic fixtures you can redistribute, not extracted game files, personal saves or proprietary SDKs.
5. Report what you tested separately for import, launch, resume and backup/restore. Mark untested combinations explicitly. Redact paths, usernames, tokens and private titles.

---

## Development Setup

### Prerequisites

- **Node.js**: 22.22.2 or later in the 22 line, 24.15.0 or later in the 24 line, or 26 and later. Node 20, 23 and 25 are not supported.
- **Rust**: Latest stable (`rustup update stable`)
- **OS-specific dependencies**:
  - **macOS**: Xcode Command Line Tools (`xcode-select --install`)
  - **Linux**: `libwebkit2gtk-4.1-dev`, `build-essential`, `curl`, `wget`, `file`, `libxdo-dev`, `libssl-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`. Sandboxed launches and the sandbox tests also need `bubblewrap`, and Ubuntu 23.10 and later need the AppArmor step in the [install guide](https://vncove.github.io/vncove/docs/install.html#linux-sandbox).
  - **Windows**: Microsoft C++ Build Tools & WebView2

### Setup Steps

```bash
# Fork the repository on GitHub first, then replace YOUR_USERNAME
git clone https://github.com/YOUR_USERNAME/vncove.git
cd vncove
git remote add upstream https://github.com/vncove/vncove.git

# Install npm packages
npm ci

# Run the desktop app in development mode
npm run tauri dev
```

---

## Testing & Verification

Before you open a pull request, make sure this passes:

```bash
# TypeScript, Vitest, Rust, Clippy and Tauri version alignment
npm run test:verify
```

---

## Architecture & Conventions

- **Frontend**: React 19, TypeScript, Vite, Zustand stores for reactive UI state.
- **Backend**: Tauri 2, Rust with pluggable `EngineCore` trait implementations in `src-tauri/src/cores/`.
- **Database**: SQLite embedded via `rusqlite` bundled.
- **Save Sync**: Local filesystem & Apple CloudDocs (iCloud Drive) integration compatible with Spark VN Reader for iOS.

See [AGENTS.md](AGENTS.md) and the [engine guide](docs/ENGINE_MODULES.md) for how the code is laid out and how to add an engine or a feature.

---

## Branches and review

Start from current upstream main. Name branches `type/issue-short-description` and use a short imperative commit subject such as `Fix duplicate imports`.

```bash
git fetch upstream
git switch -c fix/123-duplicate-imports upstream/main
```

Keep each pull request focused on one issue. Add user-visible changes under Unreleased in [CHANGELOG.md](CHANGELOG.md). Rebase on upstream/main, run the checks above and describe the fix, linked issue and test results. For Tauri dependency changes also run `npx tauri build --no-bundle`.

Request review and address feedback. A maintainer merges after review and green checks on Linux, macOS and Windows. Follow the [code of conduct](CODE_OF_CONDUCT.md).

## License

VNCove is source-available under the [PolyForm Noncommercial License 1.0.0](LICENSE). By contributing, you agree that your contributions are licensed under the same license, and that the maintainer may also offer them under other terms, such as a commercial license.
