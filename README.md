# Sektor

Blazing-fast, GPU-accelerated disk space analyzer and storage intelligence tool built with **Rust + GPUI**.

## Highlights

- **Native-Speed Parallel Scanning:** Direct macOS `getattrlistbulk(2)` bulk traversal on a bounded `rayon` work-stealing pool into a compact flat Arena Tree (~48 bytes/node), with 64-shard hard-link deduplication, APFS firmlink awareness (`/usr/share/firmlinks`), and zero symlink loops. Cross-platform `std::fs` fallback on Linux and Windows.
- **120 FPS Pure-GPUI Visualizations:** Native Metal (macOS), Vulkan/Wayland/X11 (Linux), and DirectX (Windows) rendering with interactive **Sunburst**, **Squarified Treemap**, and virtualized **File List** (`uniform_list`), synchronized with breadcrumb drill-down and non-blocking subtree fuzzy search (`nucleo-matcher`).
- **Dev & AI Bloat Intelligence:** Deterministic rule engine identifying reclaimable caches and weights (`node_modules`, Xcode `DerivedData`/Simulators, Cargo `target/`, Docker/OrbStack VM disks, Homebrew, Python `.venv`/pip/uv, Ollama/HuggingFace/LM Studio models) with safety tiers (`Safe`, `Caution`, `Review`).
- **Storage Timeline & Growth Diff:** Persists scan summaries and top directory snapshots in SQLite (`WAL` mode) so repeat scans immediately show what grew (`+Δ` bytes).
- **Safe Collector & System Tray:** Stage items from Explorer or Smart Cleanup and safely move them to the OS Trash (`trash`), updating the in-memory tree immediately without rescanning.
- **Companion Headless CLI (`sektor-cli`):** Shares the exact same `sektor-core`, `sektor-platform`, and `sektor-infra` crates with zero GPUI dependency (`volumes`, `scan`, `bloat`, `diff`, plus `--json` and `--binary`).

## Workspace Architecture

Strict unidirectional dependency flow (`gpui` never enters `core`, `platform`, `infra`, or `cli`):

```text
crates/core      Pure domain models, Arena ScanTree, bloat rules, snapshot diff, Sunburst/Treemap math
crates/platform  Isolated OS adapter (macOS getattrlistbulk, getfsstat, APFS snapshots, FDA, Trash/Reveal/QuickLook)
crates/infra     Rayon parallel scanner, streaming progress/cancel, SQLite WAL history & diff, TOML config, tracing
crates/ui        Pure GPUI 0.2.2 views, Sunburst/Treemap canvases, theme, command palette, Collector bar
crates/app       `sektor` GUI binary (mimalloc, system tray with live free-space tooltip, panic hook)
crates/cli       `sektor-cli` headless binary
```

## Quickstart

```bash
# Run the desktop app in dev mode (dependencies compile with opt-level=2 for 120 FPS)
just dev

# Run the companion CLI
just cli volumes
just cli scan ~ --top 15 --save
just cli bloat ~
just cli diff ~

# Verify formatting, strict clippy pedantic lints, and all workspace tests
just lint
just test

# Build optimized release binaries or local macOS Sektor.app bundle
just dist
just bundle-macos
```

## License

Dual-licensed under MIT or Apache-2.0.
