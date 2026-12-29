#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
extra=()
if [[ $# == 1 ]]; then
  extra=(--app "$1")
elif [[ $# != 0 ]]; then
  echo 'Usage: macos/Scripts/check.sh [path/to/ExUI Native.app]' >&2
  exit 2
fi
macos/Scripts/build-backend.sh --tests
mkdir -p target/native-check
swiftc -swift-version 6 -warnings-as-errors -target arm64-apple-macosx26.0 -module-cache-path "$PWD/target/native-cache" \
  macos/Core/*.swift macos/Checks/{Integration,PermissionFixture,RewindFixture}.swift -o target/native-check/integration
python3 -B macos/Scripts/fixture.py ${extra[@]+"${extra[@]}"} "$PWD/target/native-check/integration"
python3 -B macos/Scripts/fixture.py --antigravity ${extra[@]+"${extra[@]}"} "$PWD/target/native-check/integration"
