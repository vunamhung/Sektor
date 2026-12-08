# Rust + GPUI Desktop Boilerplate

A production-ready **Rust + GPUI** desktop application template designed for maximum runtime speed (120 FPS GPU rendering), minimal binary footprint, fast incremental builds, and clean multi-crate architecture.

## Highlights

- **Pure GPU-Accelerated UI (`gpui`):** Native Metal (macOS), Vulkan/Wayland/X11 (Linux), and DirectX (Windows) rendering with zero component-kit bloat—custom light/dark theme tokens, `TextInput`, `uniform_list` virtualization, command palette (`Cmd/Ctrl+K`), and toast notifications.
- **High-Performance Runtime:** `mimalloc` global allocator, `parking_lot` mutexes, `nucleo-matcher` fuzzy search, `jiff` timestamps, and OS system tray (`tray-icon`).
- **Clean 4-Crate Workspace:**
  - `crates/core` (`app-core`): Pure domain models, validation, config types, fuzzy search, timestamp formatting, and `thiserror` errors (zero GPUI dependency for instant unit tests).
  - `crates/infra` (`app-infra`): Atomic TOML config persistence (`dirs`), SQLite (`rusqlite` bundled) with `PRAGMA user_version` migrations, rotating file logs (`tracing`), and a Tokio background runtime (`spawn_blocking` + `async-channel`).
  - `crates/ui` (`app-ui`): Pure GPUI theme system, UI primitives, `rust-i18n` localization, `rust-embed` asset loading, and views.
  - `crates/app` (`rust-boilerplate`): Binary entrypoint, `mimalloc` global allocator, OS system tray, panic/crash hook, and window lifecycle.
- **Tuned Cargo Profiles:** Dependencies compile with `opt-level = 2` in `dev` for smooth 120 FPS scrolling while keeping workspace crates at `opt-level = 0` for fast incremental rebuilds. Includes `release` (`lto = "thin"`) and `dist` (`lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`).
- **Strict Quality Gates:** `unsafe_code = "deny"`, `clippy::pedantic`, `unwrap_used = "deny"`, `cargo-deny` (`deny.toml`), `justfile` recipes, and cross-platform GitHub Actions CI/CD.

## Quickstart

```bash
# Run the desktop app in dev mode
just dev

# Or with cargo directly
cargo run -p rust-boilerplate
```

### Common Commands (`justfile`)

- `just check` — Type-check all workspace crates
- `just test` — Run all unit tests
- `just lint` — Verify `rustfmt` and strict `clippy -D warnings`
- `just deny` — Audit licenses and advisories (`cargo-deny`)
- `just dist` — Build size-optimized distribution binary

## Using as a Template

Click **Use this template** on GitHub, clone your new repository, and update `APP_ID` in `crates/app/src/main.rs` and package metadata in `Cargo.toml`.

## License

Dual-licensed under MIT or Apache-2.0.
