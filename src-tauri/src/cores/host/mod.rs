//! Shared host platform helpers (process spawn, Wine, .app) — not engine-specific.

pub mod process;
#[cfg(windows)]
mod windows;

pub use process::*;
