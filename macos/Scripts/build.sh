#!/bin/bash
# Build the original Rust worker and the separate native Mac application.
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ $# -gt 1 || ($# == 1 && "$1" != "--refresh-web") ]]; then
    echo 'Usage: macos/Scripts/build.sh [--refresh-web]' >&2
    exit 2
fi
if [[ "$(uname -m)" != arm64 ]]; then
    echo 'Run the build from an Apple silicon shell.' >&2
    exit 1
fi
if [[ $# == 1 || ! -d web/out/_next/static || ! -f web/out/index.html ]]; then
    (
        cd web
        pnpm install --frozen-lockfile --ignore-scripts
        NEXT_TELEMETRY_DISABLED=1 pnpm build
    )
fi

macos/Scripts/build-backend.sh
output="${EXUI_NATIVE_OUTPUT_DIR:-$PWD/target}"
products="$output/native-app"
app="$products/ExUI Native.app"
xcodebuild -project macos/ExUIMac.xcodeproj -scheme ExUIMac -configuration Release \
    -destination 'platform=macOS,arch=arm64' -derivedDataPath "$output/native-xcode" \
    CONFIGURATION_BUILD_DIR="$products" build

helper="$app/Contents/MacOS/exui"
codesign --verify --deep --strict --verbose=2 "$app"
codesign --verify --strict "$helper"
expected="$(xcrun dwarfdump --uuid target/native-rust/aarch64-apple-darwin/release/exui | awk '{print $2}')"
installed="$(xcrun dwarfdump --uuid "$helper" | awk '{print $2}')"
if [[ -z "$expected" || "$expected" != "$installed" ]]; then
    echo 'The application contains an unexpected Rust executable.' >&2
    exit 1
fi
if [[ -e "$app/Contents/MacOS/fake-claude" ]]; then
    echo 'Unexpected fixture in the release bundle.' >&2
    exit 1
fi
"$helper" --version
printf 'Built %s\n' "$app"
