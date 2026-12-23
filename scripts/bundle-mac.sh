#!/bin/bash
# Package the existing release for Finder. Never install a login item here.
set -euo pipefail
cd "$(dirname "$0")/.."
binary="target/release/exui"
version="$("$binary" --version | /usr/bin/awk '{print $2}')"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
destination="ExUI.app"
if [[ -e "$destination" || -L "$destination" ]]; then
  [[ ! -L "$destination" && -f "$destination/Contents/Info.plist" ]]
  [[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$destination/Contents/Info.plist")" == "local.exui.launcher" ]]
fi
mkdir -p target/packaging
stage="$(mktemp -d "./target/packaging/.exui-build-XXXXXXXX")"
bundle="$stage/ExUI.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
/usr/bin/install -m 755 "$binary" "$bundle/Contents/MacOS/ExUI"
cat > "$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>local.exui.launcher</string>
  <key>CFBundleExecutable</key><string>ExUI</string>
  <key>CFBundleName</key><string>ExUI</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleIconFile</key><string>ExUI.icns</string>
  <key>LSUIElement</key><true/>
</dict></plist>
PLIST
/usr/bin/plutil -lint "$bundle/Contents/Info.plist"
# The existing PWA icon is a 512px PNG, also valid for the 256px Retina slot.
node - "$bundle/Contents/Resources/ExUI.icns" <<'NODE'
const fs = require("node:fs");
const png = fs.readFileSync("web/public/icon-512.png");
if (png.readUInt32BE(16) !== 512 || png.readUInt32BE(20) !== 512) throw new Error("Expected a 512px icon");
function chunk(key, payload) {
  const header = Buffer.alloc(8);
  header.write(key, 0, "ascii");
  header.writeUInt32BE(payload.length + 8, 4);
  return Buffer.concat([header, payload]);
}
fs.writeFileSync(process.argv[2], chunk("icns", Buffer.concat([chunk("ic09", png), chunk("ic14", png)])));
NODE
/usr/bin/codesign --force --sign - --timestamp=none "$bundle"
/usr/bin/codesign --verify --strict --verbose "$bundle"
"$bundle/Contents/MacOS/ExUI" --version
if [[ -d "$destination" ]]; then mv "$destination" "$stage/prior.app"; fi
if ! mv "$bundle" "$destination"; then
  if [[ -d "$stage/prior.app" ]]; then mv "$stage/prior.app" "$destination"; fi
  exit 1
fi
# Keep the prior build under target, outside the signed application.
if [[ -d "$stage/prior.app" ]]; then
  mkdir -p target/prior-bundles
  mv "$stage/prior.app" "target/prior-bundles/$(basename "$stage").app"
fi
# Finder can create .DS_Store while the project is open. A metadata file
# in the throwaway staging area must not turn a signed build into a failure.
if [[ ! -e "$stage/.DS_Store" ]]; then rmdir "$stage"; fi
printf 'Ready in %s/%s\n' "$PWD" "$destination"
