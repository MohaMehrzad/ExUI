#!/bin/bash
# Build two disposable release versions with their own trust root.
set -euo pipefail
cd "$(dirname "$0")/.."
base="$PWD"
scratch="$(mktemp -d /private/tmp/exui-update-test-XXXXXXXX)"
trap 'rm -rf "$scratch"' EXIT
mkdir -p "$scratch"/{target,scripts,web,home}
cp -R Cargo.toml Cargo.lock crates tools "$scratch/"
cp scripts/publish-update.mjs "$scratch/scripts/"
cp -R web/out "$scratch/web/"
# Clone existing compiled dependencies into the temporary target on APFS.
if [[ -d target/release ]]; then cp -cR target/release "$scratch/target/"; fi
cd "$scratch"
export CARGO_TARGET_DIR="$scratch/target"
rm crates/cui-server/src/updates/release.pub
HOME="$scratch/home" node scripts/publish-update.mjs --init
sed -i '' -E 's/^version = "[0-9]+\.[0-9]+\.[0-9]+"$/version = "0.0.1"/' Cargo.toml
cargo build --offline --release -p cui-app
cp target/release/exui launcher
sed -i '' 's/^version = "0.0.1"$/version = "0.0.2"/' Cargo.toml
cargo build --offline --release -p cui-app
HOME="$scratch/home" EXUI_DATA_DIR="$scratch/home/data" node scripts/publish-update.mjs
node "$base/scripts/update-lifecycle.mjs" "$scratch"
