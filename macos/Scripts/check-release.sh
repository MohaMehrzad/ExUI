#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
app="${1:-target/native-app/ExUI Native.app}"
if [[ $# -gt 1 || ! -x "$app/Contents/MacOS/ExUI Native" ]]; then
    echo 'Usage: macos/Scripts/check-release.sh [path/to/ExUI Native.app]' >&2
    exit 2
fi
codesign --verify --deep --strict "$app"
macos/Scripts/build-backend.sh --tests
mkdir -p target/native-check
swiftc -swift-version 6 -warnings-as-errors -target arm64-apple-macosx26.0 -module-cache-path "$PWD/target/native-cache" \
    macos/Core/*.swift macos/Checks/Release.swift -o target/native-check/release
python3 -B macos/Scripts/fixture.py --app "$app" "$PWD/target/native-check/release"
