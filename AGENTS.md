# Agent & Contributor Guide

## Architecture Rules

1. **Unidirectional Crate Dependencies:** `app` -> `ui` & `infra` & `platform` -> `core`; `cli` -> `infra` & `platform` & `core`. Never import `gpui` into `core`, `platform`, `infra`, or `cli`.
2. **Isolated `unsafe` Boundary:** `unsafe_code` is denied workspace-wide. Only `crates/platform` may call OS syscalls (`getattrlistbulk`, `statfs`, `fs_snapshot_list`) via narrow `#[allow(unsafe_code)]` blocks with `// SAFETY:` comments wrapped in safe Rust APIs.
3. **No Panics in Production Paths:** `unwrap_used` is denied workspace-wide. Propagate errors with `CoreError` (`core`/`platform`/`infra`) or `anyhow::Result` (`app`/`cli`), and surface user-facing errors via UI toasts.
4. **Async & Parallel Offloading:** Run filesystem scanning on a bounded `rayon` pool and SQLite/OS work on `AsyncRuntime` (`tokio`), bridging progress and results to GPUI via `async_channel` and `cx.spawn`.
5. **Stable `ElementId`s & English UI:** Key repeated UI elements by domain IDs (`NodeId`, scan ID, path hash), never vector index. Keep all UI copy strictly in English.
6. **Keep Files Focused:** Keep every source file concise (`<= 250 lines`).

## Verification

Before committing any change, run:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
