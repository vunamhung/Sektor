# Changelog

All notable changes to **Sektor** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.9.0] - 2026-12-09

### Added
- **Instant Binary Index Cache (`.skt` v2) & macOS FSEvents Live Delta Engine:**
  - Compact 52-byte/node flat binary arena serialization (`SKTR` v2) with FNV-1a integrity verification, zero-clone persistence, monotonic save generation guards, and automatic 1 GB LRU cache eviction (`IndexStore`).
  - Native macOS `CoreServices/FSEvents` integration (`FSEventsCopyUUIDForDevice`, historical replay since saved event ID, and lossless coalescing live watcher on a serial GCD queue).
  - Shallow-first subtree incremental patcher with copy-on-write arena compaction, adaptive subtree roll-up coalescing (`MAX_PATCH_DIRS = 2048`), APFS `/System/Volumes/Data` firmlink mapping, and automatic `Library/CloudStorage` / Spotlight filtering.
  - Instant startup auto-hydration from cached `.skt` index with live `● Live` sync status pills in the Explorer stats bar and periodic Live Timeline snapshot recording.
- **macOS APFS Storage Insights & Snapshots Inspector:**
  - Direct `ATTR_CMN_FLAGS` (`SF_DATALESS`) cloud-stub detection inside `getattrlistbulk(2)` (zero extra syscalls) so cloud-only files do not inflate local physical disk usage.
  - Zero-subprocess CoreFoundation APFS Purgeable Space reporting and APFS Clone Overlap accounting on root volume scans.
  - Dedicated **Storage** inspector view displaying `HiddenSpaceBreakdown` and APFS Local Snapshots with guarded 2-step deletion (`tmutil deletelocalsnapshots`).
- **Smart Cleanup v2, Largest Files, & Exact Duplicate Finder:**
  - Three sub-tabs inside Smart Cleanup: **Dev & AI Bloat** (with safety tier filter pills and live text search), **Largest Files** (`>= 50 MB`), and on-demand **Duplicates** (`>= 1 MB`, 2-phase 8 KiB sample + streaming full digest + byte-for-byte verification, hardlink & iCloud dataless safe, with one-click `Stage Extra Copies`).
  - Expanded developer bloat rules covering `.next`, `.nuxt`, `.turbo`, `dist`/`build`, `Pods`, `.gradle/caches`, `.m2/repository`, `.rustup/toolchains`, `.nvm/versions`, and macOS `Library/Caches/*` (`>= 100 MB`).
- **Collector v2 & Pro Desktop UX:**
  - Guarded 2-step **Delete Permanently** (protecting filesystem roots, `$HOME`, OS directories, and Unix volume mount boundaries) and **Empty Trash** directly from the Collector bar.
  - Live scan completion percentage (`%`) with monotonic tree-weight + volume-usage blending and a dedicated initial-scan progress card.
  - Right-click context menus across Sunburst wedges, Treemap tiles, and Explorer rows (`Stage/Unstage`, `Reveal`, `QuickLook Preview`, `Open in Terminal`, `Copy Path`).
  - Explorer keyboard navigation (`Up`/`Down` with auto-scroll, `Enter`, `Backspace`, `Space` QuickLook, `Cmd/Ctrl+Backspace` to stage) and Settings Index Cache management (`Clear Cache`).
- **Headless CLI (`sektor-cli`) & Release Packaging:**
  - Added `--incremental` (`-i`) flag on `scan`, plus new `largest` and `dupes` subcommands supporting `--min-mb`, `--top`, `--binary`, and `--json`.
  - Added `scripts/package-macos.sh` (`just dmg`) for macOS `.app` bundle + compressed `.dmg` packaging (with optional Developer ID signing and notarization) and multi-platform GitHub Actions release automation.

### Fixed
- Fixed `rust-i18n` locale loading (`_version: 1` in `assets/locales/en.yml`) so all UI labels render properly instead of raw keys.
- Eliminated redundant per-directory `fstat(2)` syscalls on macOS `getattrlistbulk(2)` scans and enabled `opt-level = 2` for core scanning/indexing crates in dev profile.
- Fixed cross-platform CI compatibility (`libc` pin `<0.2.190` for Linux `xattr`, `unused_mut` in non-macOS context menu, Windows unused `libc` manifest warning) and patched `rusqlite` / `serde_json` security advisories.

## [0.1.0] - 2026-12-08

### Added
- Initial Pure Rust + GPUI (`0.2.2`) 6-crate workspace (`core`, `platform`, `infra`, `ui`, `app`, `cli`).
- High-throughput macOS `getattrlistbulk(2)` parallel scanner with 64-shard hardlink deduplication, firmlink traversal, and cross-platform `std::fs` fallback.
- Interactive 120 FPS Metal/Vulkan/DX12 Sunburst, Squarified Treemap, virtualized Explorer list, subtree fuzzy search, Dev & AI Bloat detection, SQLite WAL Timeline Diff, Trash Collector, Command Palette (`Cmd+K`), system tray, and companion `sektor-cli`.

[Unreleased]: https://github.com/z9Studio/sektor/compare/v0.9.0...HEAD
[0.9.0]: https://github.com/z9Studio/sektor/releases/tag/v0.9.0
[0.1.0]: https://github.com/z9Studio/sektor/commit/e118366
