# Agent & Contributor Guide

## Architecture Rules

1. **Unidirectional Crate Dependencies:** `app` -> `ui` & `infra` -> `core`. Never import `gpui` into `crates/core` or `crates/infra`.
2. **No Panics in Production Paths:** `unwrap_used` is denied workspace-wide. Propagate errors with `CoreError` (`core`/`infra`) or `anyhow::Result` (`app`), and surface user-facing errors via UI notifications.
3. **Async Offloading:** Run blocking I/O and SQLite queries on `AsyncRuntime` (`tokio`), then bridge results back to GPUI entities via `async_channel` and `cx.spawn`.
4. **Stable `ElementId`s:** Always key repeated UI elements by domain IDs (e.g., `("note-row", uid)`), never by vector index.
5. **Keep Files Focused:** Split views, dialogs, and helpers into small modules (<= 250 lines).

## Verification

Before committing any change, run:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
