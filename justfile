set shell := ["bash", "-euo", "pipefail", "-c"]

# Run the desktop application in dev mode
dev:
    cargo run -p rust-boilerplate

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
    cargo build --profile profiling -p rust-boilerplate

# Build optimized distribution binary
dist:
    cargo build --profile dist -p rust-boilerplate
