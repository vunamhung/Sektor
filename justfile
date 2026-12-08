set shell := ["bash", "-euo", "pipefail", "-c"]

# Run the Sektor desktop app in dev mode
dev:
    cargo run -p sektor

# Run the Sektor CLI
cli *args:
    cargo run -p sektor-cli -- {{args}}

# Type-check all workspace crates
check:
    cargo check --workspace --all-targets

# Run all workspace tests
test:
    cargo test --workspace

# Run formatting check and strict clippy lints
lint:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings

# Format all code
fmt:
    cargo fmt --all

# Check licenses and security advisories (requires cargo-deny)
deny:
    cargo deny check

# Check documentation links and warnings
doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps

# Build release binary with line-table debug symbols for flamegraphs/samply
profile:
    cargo build --profile profiling -p sektor -p sektor-cli

# Build optimized distribution binaries
dist:
    cargo build --profile dist -p sektor -p sektor-cli

# Package macOS .app bundle into target/dist/Sektor.app
bundle-macos *args:
    ./scripts/package-macos.sh --app-only {{args}}

# Build and package macOS .app bundle and compressed .dmg installer
dmg *args:
    ./scripts/package-macos.sh {{args}}
