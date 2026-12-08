# Sektor v0.1 MVP — Architecture & Design Specification

## 1. Intent & Product Positioning

**Sektor** is a GPU-accelerated, native-speed disk space analyzer and storage intelligence desktop application built in **Rust + GPUI** (`vunamhung/Sektor`, public, MIT OR Apache-2.0).

Target user: macOS power users and developers who want DaisyDisk-grade visual polish paired with modern developer/AI storage intelligence, sub-second repeat navigation, and a companion CLI.

### Core Differentiation (Why 10x Better)
1. **Native-speed parallel scanning with compact memory**: Direct macOS `getattrlistbulk` traversal on a bounded `rayon` work-stealing pool into a flat Arena Tree (~40–48 bytes/node, zero per-node heap strings), accurately accounting for allocated blocks, APFS firmlinks, and hard-link deduplication.
2. **Multi-view 120 FPS exploration**: Synchronized **Sunburst** (custom GPUI `canvas` + `PathBuilder`), **Squarified Treemap**, and virtualized **File List** (`uniform_list`) with instant fuzzy search (`nucleo-matcher`) across the scanned tree.
3. **Dev & AI Bloat Intelligence**: Rule-based detector identifying reclaimable caches (`node_modules`, Xcode `DerivedData`/Simulators, Cargo `target`, Docker/OrbStack disks, Homebrew, Python `.venv`/pip, Ollama/HuggingFace/LM Studio weights) with safety tiers (`Safe`, `Caution`, `Review`).
4. **Storage Timeline Diff**: Lightweight directory snapshots persisted in SQLite (`rusqlite`) so repeat scans immediately surface what grew since the previous scan (`+Δ` bytes).
5. **Safe Collector + Companion CLI**: Staging bar with non-destructive **Move to Trash** by default (`trash` crate), plus a headless `sektor` CLI binary sharing the exact same engine.

## 2. Goals, Non-Goals & Anti-Goals

### Goals (v0.1 MVP)
- Rebrand boilerplate (`rust-boilerplate` → `sektor`, `APP_ID = "sektor"`, `Sektor` window/tray title, remove demo `Notes` feature).
- Scan any mounted volume or user-chosen directory with live streaming progress, cancelation, and accurate physical vs. logical size reporting.
- Render interactive Sunburst (click to drill down, center click to go up, hover tooltip), Squarified Treemap, and virtualized List kept in sync with breadcrumb navigation and fuzzy search.
- Detect Dev & AI bloat categories with 1-click staging into the Collector bar.
- Persist scan summary + top-N directory snapshots (depth ≤ 4, size ≥ 10 MB) in SQLite and compute delta diffs against the prior scan of the same root.
- Provide macOS Full Disk Access (FDA) status indicator, Reveal in Finder (`open -R`), Quick Look preview (`qlmanage -p`), and safe Move to Trash.
- Ship `crates/cli` (`sektor-cli` binary `sektor-cli` or `sektor` subcommands: `scan`, `bloat`, `volumes`).
- Pass `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and cross-platform CI (`macos`, `ubuntu`, `windows`).

### Non-Goals (Deferred to v0.2+)
- Privileged root helper daemon (`SMAppService` / `SMJobBless`) — v0.1 uses unprivileged user + FDA access and reports unreadable directories and `Hidden Space = volume_used - scanned_bytes`.
- Cloud storage scanning (Google Drive, Dropbox, OneDrive, Box, iCloud remote-only).
- Live FSEvents background indexing daemon and APFS `clonefile` content deduplication.
- Sparkle 2 auto-updater, `.app` notarization, and DMG signing pipeline (v0.1 provides a minimal local `.app` packager script in `justfile`).

### Anti-Goals
- Never permanently delete files silently (default action is always OS Trash; no implicit `rm -rf`).
- Never block the GPUI main thread with filesystem I/O, tree building, or SQLite writes.
- Never violate workspace `unsafe_code = "deny"` outside the isolated `crates/platform` crate.
- Never exceed 250 lines per source file or include non-English text in UI strings.

## 3. Approaches Considered

| Approach | Summary | Trade-offs | Decision |
|---|---|---|---|
| **A. Pure Rust + GPUI + thin `crates/platform`** | Keep 100% of `rust-boilerplate` GPUI/Metal stack; isolate macOS syscalls in one crate with cross-platform fallback. | Single language & `cargo` build, zero-copy Arena Tree access in UI, 120 FPS Metal, cross-platform CI; requires custom GPUI `canvas` Sunburst/Treemap and small macOS syscall wrapper. | **Selected** |
| **B. Hybrid Rust Core + SwiftUI/AppKit (UniFFI)** | Keep `core`/`infra` in Rust, replace `ui`/`app` with Xcode SwiftUI/AppKit. | 100% Apple HIG out of the box, but discards boilerplate UI, adds dual build + FFI overhead, and locks out Linux/Windows. | Rejected |
| **C. Tauri (Rust + WebView)** | Rust scanner with React/Canvas frontend. | High WebView RAM overhead (~150–250 MB) and less crisp 120Hz native feel. | Rejected |

## 4. Workspace & Crate Architecture

Strict unidirectional dependency graph (no `gpui` in `core`, `platform`, `infra`, or `cli`):

```text
crates/core      — Pure domain types, Arena ScanTree, Sunburst/Treemap math, Bloat rules, Diff engine, Formatting, AppConfig, CoreError (ZERO gpui, ZERO unsafe)
crates/platform  — OS adapter: macOS fast scanner (getattrlistbulk, statfs, firmlinks, APFS snapshots/purgeable query, FDA probe, Trash/Reveal/QuickLook) + safe std::fs fallback on Linux/Windows (ONLY crate allowing narrow `unsafe`)
crates/infra     — Rayon parallel scan orchestrator, streaming ScanEvent channel, SQLite scan history & snapshot diff repo, atomic TOML config, Tokio AsyncRuntime, tracing logs
crates/ui        — Pure GPUI 0.2.2 views: Sidebar/Volumes, Explorer (Sunburst canvas + Treemap canvas + virtualized List), Smart Cleanup, Timeline Diff, Collector bar, Command Palette, Theme (English-only UI)
crates/app       — GUI binary `sektor` (mimalloc, system tray with disk free-space tooltip, panic hook, window lifecycle)
crates/cli       — Headless CLI binary `sektor-cli` (`volumes`, `scan`, `bloat` with `--json` and table output)
```

### Cargo & Lint Policy
- Move `gpui` Linux features (`wayland`, `x11`) to `[target.'cfg(target_os = "linux")'.dependencies]` so macOS builds stay lean.
- Keep `[workspace.lints.rust] unsafe_code = "deny"` and `unwrap_used = "deny"` globally.
- Only `crates/platform/Cargo.toml` overrides `[lints.rust] unsafe_code = "warn"` (never blanket allow) with explicit `#[allow(unsafe_code)]` + `// SAFETY:` comments strictly on syscall boundary functions.
- Added workspace crates (all MIT/Apache-2.0/BSD/ISC compliant with `deny.toml`): `rayon`, `libc`, `trash`, `clap` (CLI only), `rfd` (optional folder picker, or macOS `osascript`/native file dialog via `rfd` — check license/deps in `deny.toml`).

## 5. Core Data Structures & Algorithms

### 5.1 Compact Arena Tree (`crates/core/src/tree.rs`)
- `NodeId(pub u32)` where `NodeId(0)` is scan root.
- `NodeKind`: `Directory`, `File`, `Symlink`, `Other`.
- `FileNode`:
  - `parent: Option<NodeId>`, `children_start: u32`, `children_len: u32`
  - `name_offset: u32`, `name_len: u16` (slice into single `names: String` arena)
  - `physical_size: u64` (allocated disk blocks), `logical_size: u64`
  - `file_count: u32`, `dir_count: u32`, `modified_epoch: i64`
  - `kind: NodeKind`, `category: FileCategory`, `permission_denied: bool`
- Finalization performs bottom-up aggregation and packs children into contiguous slices sorted descending by `physical_size`, enabling O(1) slice lookups for Sunburst, Treemap, and `uniform_list`.
- Path reconstruction walks `parent` pointers to root on demand (never stores full `PathBuf` per node).

### 5.2 Parallel Scanner & macOS Accuracy (`crates/platform` + `crates/infra/src/scanner.rs`)
- **macOS fast path**: `open(O_RDONLY | O_DIRECTORY | O_NOFOLLOW)` + `getattrlistbulk` with a 128 KiB stack/reused buffer fetching `ATTR_CMN_NAME`, `ATTR_CMN_OBJTYPE`, `ATTR_CMN_FILEID`, `ATTR_CMN_MODTIME`, `ATTR_FILE_ALLOCSIZE`, `ATTR_FILE_TOTALSIZE`, `ATTR_FILE_LINKCOUNT`.
- **Correctness invariants**:
  - Never follow symlinks (`O_NOFOLLOW`, `DT_LNK` recorded as `Symlink` with 0 recursed children).
  - Stay within starting `st_dev` (prevent crossing into `/Volumes/*`, `/dev`, or APFS mount loops), while respecting macOS `/usr/share/firmlinks` when scanning `/` (map root scan to `/System/Volumes/Data` or deduplicate firmlink targets so Data volume is never double-counted).
  - Hard-link deduplication: track `(dev, file_id)` in a sharded concurrent set only when `link_count > 1`; count physical bytes once on first sight, subsequent links record `physical_size = 0`.
  - Cancelation: `Arc<AtomicBool>` checked per directory; stops within <50 ms.
  - Streaming progress: emit `ScanEvent::Progress { files_scanned, bytes_scanned, current_path }` throttled every 50 ms via `async_channel`, followed by `ScanEvent::Completed(Arc<ScanResult>)`.

### 5.3 Dev & AI Bloat Rule Engine (`crates/core/src/bloat.rs`)
Deterministic path/pattern matcher evaluated in a single linear pass over the finished `ScanTree`:
- **Safe**: Xcode `DerivedData`, `~/Library/Caches/Homebrew`, `~/.cargo/registry/cache`, `~/.npm`, `~/.pnpm-store`, `~/.cache/pip`, `~/.cache/uv`.
- **Caution**: `node_modules`, Rust `target` (when sibling `Cargo.toml` exists), Python `.venv` / `venv`, Xcode `iOS DeviceSupport` / `CoreSimulator/Caches`.
- **Review**: AI model stores (`~/.ollama/models`, `~/.cache/huggingface`, `~/.lmstudio/models`), Docker/OrbStack disk images (`Docker.raw`, `OrbStack`), `~/Downloads` archives > 500 MB.
Each match yields `BloatFinding { node_id, category, safety, rule_name, reclaimable_bytes, path }`.

### 5.4 SQLite Snapshot History & Diff (`crates/infra/src/db.rs`)
Migrate SQLite schema (v1 replaced cleanly for fresh Sektor DB; keep idempotent `PRAGMA user_version = 1`):
- `scans(id, root_path, scanned_at, total_physical_bytes, total_logical_bytes, file_count, dir_count, volume_total_bytes, volume_free_bytes, duration_ms)`
- `dir_snapshots(scan_id, rel_path, physical_size, file_count)` — stores top 500 directories (depth ≤ 4, size ≥ 10 MB) per scan.
- Diff engine (`crates/core/src/diff.rs`): compares latest scan of `root_path` against a prior scan, returning `DirDelta { rel_path, prev_bytes, curr_bytes, delta_bytes }` sorted by `delta_bytes DESC`.

### 5.5 Visualization Layout Math (`crates/core/src/layout.rs`)
Pure, unit-tested geometry (no GPUI dependency):
- **Sunburst**: computes up to 4 concentric rings from focused `NodeId`; children under `1.5%` of parent angle are merged into a single synthetic `"Smaller items"` arc (capped at 120 arcs per ring for guaranteed 120 FPS); provides O(N) polar hit-test `hit_test(dx, dy, radius) -> Option<SunburstArcId>`.
- **Squarified Treemap**: classic Bruls-Huizing-van Wijk squarification on immediate children of focused `NodeId`, normalized to `[0..1] x [0..1]` rects with O(N) rect hit-test.

## 6. UI Layout & Interaction (`crates/ui`)

- **Theme**: Dark & Light tokens extending boilerplate `ThemeColors` with a curated 8-color categorical ring palette (`Code`, `Media`, `Archives`, `Apps`, `Caches`, `AI/Data`, `System`, `Other`).
- **Workspace Shell**:
  - **Sidebar (220px)**: Volume list (capacity gauge + free space + Scan button) + `Scan Folder…` button + Navigation (`Explorer`, `Smart Cleanup`, `Timeline`, `Settings`) + macOS FDA badge (`Full Disk Access: Granted / Limited` with click to open System Settings).
  - **Explorer**: Breadcrumb bar + View switcher (`Sunburst` | `Treemap` | `List`) + live search input (`Cmd+F`) + Rescan/Cancel button. Split canvas (left 50%, Sunburst or Treemap with hover tooltip + click drill-down + center up) and virtualized `uniform_list` (right 50%, sorted by size, hover `+ Collect` and `Reveal` buttons).
  - **Smart Cleanup**: Summary header (total reclaimable bytes by safety tier), grouped category cards, individual checkboxes, `Stage Selected` → Collector.
  - **Timeline**: Scan history selector for active root + top growing/shrinking directory deltas (`+Δ` / `-Δ`).
  - **Bottom Collector Bar**: Shows staged item count & reclaimable bytes, expandable item list, `Move to Trash` primary button (moves via `trash`, prunes nodes from in-memory `ScanTree`, shows toast), and `Clear`.
- **Keyboard Shortcuts**: `Cmd+K` Command Palette, `Cmd+F` focus search, `Backspace`/`Esc` navigate up / close palette, `Cmd+R` rescan.

## 7. Left to the Builder
- Exact pixel spacing, animation easing curves, and exact RGB hex codes for the 8 categorical colors.
- Whether `rfd` or `open` / macOS `NSOpenPanel` (or `osascript` fallback) is cleanest under `deny.toml` license constraints for folder picking.
- Exact SQLite indexing tuning and batch size for `dir_snapshots` inserts.
