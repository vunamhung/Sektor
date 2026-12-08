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

# Package local macOS .app bundle into target/dist/Sektor.app
bundle-macos:
    cargo build --profile dist -p sektor -p sektor-cli
    rm -rf target/dist/Sektor.app
    mkdir -p target/dist/Sektor.app/Contents/MacOS target/dist/Sektor.app/Contents/Resources
    cp target/dist/sektor target/dist/Sektor.app/Contents/MacOS/Sektor
    cp target/dist/sektor-cli target/dist/Sektor.app/Contents/MacOS/sektor-cli
    printf '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n<plist version="1.0"><dict><key>CFBundleExecutable</key><string>Sektor</string><key>CFBundleIdentifier</key><string>com.vunamhung.sektor</string><key>CFBundleName</key><string>Sektor</string><key>CFBundleShortVersionString</key><string>0.1.0</string><key>CFBundleVersion</key><string>0.1.0</string><key>CFBundlePackageType</key><string>APPL</string><key>NSHighResolutionCapable</key><true/></dict></plist>\n' > target/dist/Sektor.app/Contents/Info.plist
