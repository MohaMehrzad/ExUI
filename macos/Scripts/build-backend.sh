#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ $# -gt 1 || ($# == 1 && "$1" != "--tests") ]]; then
  echo 'Usage: macos/Scripts/build-backend.sh [--tests]' >&2
  exit 2
fi
if [[ ! -d web/out/_next/static || ! -f web/out/index.html ]]; then
  echo "Run make web in the repository root before building the Rust release." >&2
  exit 1
fi
targets=(-p cui-app)
if [[ "${1:-}" == "--tests" ]]; then targets+=(-p fake-claude); fi
export MACOSX_DEPLOYMENT_TARGET=26.0
# Retain symbols in the build tree. Stripping host proc macros can break dyld on newer SDKs.
export CARGO_PROFILE_RELEASE_STRIP=none
triple=aarch64-apple-darwin
cargo build --locked --target "$triple" --target-dir target/native-rust --release "${targets[@]}"
xcrun lipo -verify_arch arm64 "target/native-rust/$triple/release/exui"
