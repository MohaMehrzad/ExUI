#!/bin/bash
# Build a local preview from a clean checkout. Never install it or publish to the server feed.
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ $# != 0 ]]; then
    echo 'Usage: macos/Scripts/package-dmg.sh' >&2
    exit 2
fi

work="$(mktemp -d /private/tmp/exui-dmg.XXXXXXXX)"
mount="$work/mounted"
attached=false
cleanup() {
    if [[ "$attached" == true ]]; then
        diskutil eject "$mount" || return 1
    fi
    rm -rf "$work"
}
trap cleanup EXIT

# Use fresh Xcode outputs so changing the copied helper always re-signs the outer app.
printf 'GCC_GENERATE_DEBUGGING_SYMBOLS = NO\nCOPY_PHASE_STRIP = YES\n' > "$work/packaging.xcconfig"
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home/builder"$'\x1f'"--remap-path-prefix=$PWD=/src" \
    XCODE_XCCONFIG_FILE="$work/packaging.xcconfig" EXUI_NATIVE_OUTPUT_DIR="$work" \
    macos/Scripts/build.sh --refresh-web

name="ExUI Native.app"
app="$work/native-app/$name"
info="$app/Contents/Info.plist"
version="$(plutil -extract CFBundleShortVersionString raw "$info")"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ "$(plutil -extract CFBundleIdentifier raw "$info")" == local.exui.native ]]
cmp LICENSE "$app/Contents/Resources/LICENSE"
for program in "$app/Contents/MacOS/ExUI Native" "$app/Contents/MacOS/exui"; do
    [[ "$(xcrun lipo -archs "$program")" == arm64 ]]
    if LC_ALL=C grep -aFq -e '/Users/' -e "$HOME/" -e "$PWD/" -e "$work/" "$program"; then
        echo "Local build paths remain in $(basename "$program")." >&2
        exit 1
    elif [[ $? != 1 ]]; then
        echo "Unable to check $(basename "$program") for local paths." >&2
        exit 1
    fi
done

file="ExUI-Native-$version-arm64.dmg"
out="$PWD/target/native-dist/$version"
if [[ -e "$out" ]]; then
    echo "Move the previous output at $out before repackaging." >&2
    exit 1
fi
mkdir "$work/source" "$mount"
ditto --noextattr "$app" "$work/source/$name"
ln -s /Applications "$work/source/Applications"
if diskutil image create from --help >/dev/null 2>&1; then
    diskutil image create from --format UDZO --volumeName "ExUI Native" "$work/source" "$work/$file"
    diskutil image attach --readOnly --nobrowse --mountPoint "$mount" "$work/$file"
else
    hdiutil create -format UDZO -fs APFS -volname "ExUI Native" -srcfolder "$work/source" "$work/$file"
    hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$work/$file"
fi
attached=true
hdiutil verify "$work/$file"
[[ "$(readlink "$mount/Applications")" == /Applications ]]
ditto "$mount/$name" "$work/$name"
diskutil eject "$mount"
attached=false
diff -qr "$app" "$work/$name"
codesign --verify --deep --strict "$work/$name"
codesign --verify --strict "$work/$name/Contents/MacOS/exui"
"$work/$name/Contents/MacOS/exui" --version

(cd "$work" && shasum -a 256 "$file" > SHA256SUMS.txt)
mkdir -p "$PWD/target/native-dist"
mkdir "$out"
mv "$work/$file" "$work/SHA256SUMS.txt" "$out/"
(cd "$out" && shasum -a 256 -c SHA256SUMS.txt)
printf 'Verified %s\n' "$out/$file"
