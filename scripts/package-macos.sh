#!/usr/bin/env bash
set -euo pipefail

# Build and package Sektor as a macOS .app bundle and compressed .dmg installer.
# Options: --skip-build, --app-only, -h/--help
# Env: SEKTOR_VERSION, APPLE_SIGN_IDENTITY, APPLE_NOTARY_PROFILE

APP_NAME="Sektor"
BUNDLE_ID="com.vunamhung.sektor"
MIN_MACOS_VERSION="13.0"
SKIP_BUILD=false
APP_ONLY=false

die() { echo "Error: $*" >&2; exit 1; }
usage() {
  echo "Usage: scripts/package-macos.sh [--skip-build] [--app-only]"
  echo "  --skip-build  Reuse existing target/dist binaries without running cargo build"
  echo "  --app-only    Create Sektor.app only (skip .dmg creation and notarization)"
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-build) SKIP_BUILD=true ;;
    --app-only) APP_ONLY=true ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; die "unknown option: $1" ;;
  esac
  shift
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

IS_MACOS=false
if [[ "$(uname -s)" == "Darwin" ]]; then IS_MACOS=true; fi
if [[ "${APP_ONLY}" == false && "${IS_MACOS}" != true ]]; then die "creating a .dmg requires macOS (hdiutil unavailable)"; fi
if [[ -n "${APPLE_SIGN_IDENTITY:-}" && "${IS_MACOS}" != true ]]; then die "APPLE_SIGN_IDENTITY requires macOS (codesign unavailable)"; fi
if [[ "${APP_ONLY}" == false && -n "${APPLE_NOTARY_PROFILE:-}" && -z "${APPLE_SIGN_IDENTITY:-}" ]]; then
  die "APPLE_NOTARY_PROFILE requires APPLE_SIGN_IDENTITY"
fi

read_workspace_version() {
  awk '
    /^\[workspace\.package\]/ { in_section = 1; next }
    /^\[/ { in_section = 0 }
    in_section && /^[[:space:]]*version[[:space:]]*=[[:space:]]*"[^"]+"/ {
      sub(/^[^"]*"/, ""); sub(/".*$/, ""); print; exit
    }
  ' "${REPO_ROOT}/Cargo.toml"
}

VERSION="${SEKTOR_VERSION:-$(read_workspace_version)}"
VERSION="${VERSION#v}"
[[ -n "${VERSION}" && "${VERSION}" =~ ^[0-9][0-9A-Za-z._+-]*$ ]] || die "invalid or missing version: '${VERSION}'"

TARGET_DIR="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
DIST_DIR="${TARGET_DIR%/}/dist"
APP_BIN="${DIST_DIR}/sektor"
CLI_BIN="${DIST_DIR}/sektor-cli"
APP_DIR="${DIST_DIR}/${APP_NAME}.app"
MACOS_DIR="${APP_DIR}/Contents/MacOS"
DMG_PATH="${DIST_DIR}/${APP_NAME}-${VERSION}.dmg"

STAGING_DIR=""
cleanup() { if [[ -n "${STAGING_DIR}" && -d "${STAGING_DIR}" ]]; then rm -rf "${STAGING_DIR}"; fi; }
trap cleanup EXIT

if [[ "${SKIP_BUILD}" == false ]]; then
  echo "==> Building distribution binaries (Sektor ${VERSION})"
  cargo build --profile dist -p sektor -p sektor-cli
else
  echo "==> Skipping cargo build (--skip-build)"
fi

for bin in "${APP_BIN}" "${CLI_BIN}"; do
  [[ -f "${bin}" ]] || die "missing binary '${bin}'; run without --skip-build first"
done

echo "==> Assembling ${APP_NAME}.app"
rm -rf "${APP_DIR}"
mkdir -p "${MACOS_DIR}" "${APP_DIR}/Contents/Resources"
install -m 755 "${APP_BIN}" "${MACOS_DIR}/${APP_NAME}"
install -m 755 "${CLI_BIN}" "${MACOS_DIR}/sektor-cli"

cat > "${APP_DIR}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDisplayName</key><string>${APP_NAME}</string>
  <key>CFBundleExecutable</key><string>${APP_NAME}</string>
  <key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>${APP_NAME}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>LSMinimumSystemVersion</key><string>${MIN_MACOS_VERSION}</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

if [[ "${IS_MACOS}" == true ]]; then
  xattr -cr "${APP_DIR}"
  if [[ -n "${APPLE_SIGN_IDENTITY:-}" ]]; then
    echo "==> Signing binaries and app bundle with identity: ${APPLE_SIGN_IDENTITY}"
    codesign --force --options runtime --timestamp --sign "${APPLE_SIGN_IDENTITY}" "${MACOS_DIR}/sektor-cli"
    codesign --force --options runtime --timestamp --sign "${APPLE_SIGN_IDENTITY}" "${MACOS_DIR}/${APP_NAME}"
    codesign --force --options runtime --timestamp --sign "${APPLE_SIGN_IDENTITY}" "${APP_DIR}"
  else
    echo "==> Applying ad-hoc signature for local macOS execution"
    codesign --force --deep --sign - "${APP_DIR}"
  fi
  codesign --verify --deep --strict "${APP_DIR}"
fi

if [[ "${APP_ONLY}" == false ]]; then
  echo "==> Creating compressed UDZO DMG"
  TMP_BASE="${TMPDIR:-/tmp}"
  STAGING_DIR="$(mktemp -d "${TMP_BASE%/}/sektor-dmg.XXXXXX")"
  ditto "${APP_DIR}" "${STAGING_DIR}/${APP_NAME}.app"
  ln -s /Applications "${STAGING_DIR}/Applications"
  rm -f "${DMG_PATH}"
  hdiutil create -volname "${APP_NAME}" -srcfolder "${STAGING_DIR}" -ov -format UDZO -imagekey zlib-level=9 "${DMG_PATH}"

  if [[ -n "${APPLE_SIGN_IDENTITY:-}" ]]; then
    echo "==> Signing DMG with identity: ${APPLE_SIGN_IDENTITY}"
    codesign --force --timestamp --sign "${APPLE_SIGN_IDENTITY}" "${DMG_PATH}"
  fi

  if [[ -n "${APPLE_NOTARY_PROFILE:-}" ]]; then
    echo "==> Submitting DMG for notarization (profile: ${APPLE_NOTARY_PROFILE})"
    xcrun notarytool submit "${DMG_PATH}" --keychain-profile "${APPLE_NOTARY_PROFILE}" --wait
    echo "==> Stapling notarization ticket"
    xcrun stapler staple "${DMG_PATH}"
  fi
fi

APP_SIZE="$(du -sh "${APP_DIR}" | awk '{print $1}')"
echo ""
echo "Packaging complete (Sektor ${VERSION}):"
echo "  App bundle : ${APP_DIR#${REPO_ROOT}/} (${APP_SIZE})"
if [[ "${APP_ONLY}" == false ]]; then
  DMG_SIZE="$(du -sh "${DMG_PATH}" | awk '{print $1}')"
  echo "  DMG image  : ${DMG_PATH#${REPO_ROOT}/} (${DMG_SIZE})"
fi
