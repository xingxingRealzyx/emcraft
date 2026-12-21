#!/bin/bash
# Build the local architecture with the installed Rust and macOS toolchains.
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=13.0 COPYFILE_DISABLE=1
cargo build --release --locked
for resource in ui/{index.html,appearance.css,appearance.js,i18n.js,en.js,main.css,main.js}; do
    test -s "$resource" || { echo "$resource is missing or empty" >&2; exit 1; }
done
report=examples/guarded-patch-report.json
test -s "$report" || { echo "Missing patch example report: $report" >&2; exit 1; }
mkdir -p dist
stage="$(mktemp -d "$PWD/dist/.EMCraft.XXXXXXXX")"
trap 'rm -rf "$stage"' EXIT
bundle="$stage/EMCraft.app"
contents="$bundle/Contents"
mkdir -p "$contents"/{MacOS,Helpers,Resources}
cp app/Info.plist "$contents/"
cp -R ui app/{zh-Hans,en}.lproj "$contents/Resources/"
cp "$report" "$contents/Resources/"
cp "${CARGO_TARGET_DIR:-target}/release/emcraft" "$contents/Helpers/emcraft"
app/compile-swift.sh -swift-version 5 app/Icon.swift -o "$stage/MakeIcon"
"$stage/MakeIcon" "$stage/EMCraft.iconset"
iconutil -c icns "$stage/EMCraft.iconset" -o "$contents/Resources/EMCraft.icns"
app/compile-swift.sh -target "$(uname -m)-apple-macosx${MACOSX_DEPLOYMENT_TARGET}" -O -swift-version 5 app/main.swift app/Solver.swift app/Appearance.swift -o "$contents/MacOS/EMCraft"
codesign --force --sign - --identifier com.xingxingrealzyx.emcraft.cli "$contents/Helpers/emcraft"
codesign --force --sign - "$bundle"
codesign --verify --strict --deep "$bundle"
dest="$PWD/dist/EMCraft.app"
if [[ -e "$dest" ]]; then
    [[ "$(plutil -extract CFBundleIdentifier raw "$dest/Contents/Info.plist")" == com.xingxingrealzyx.emcraft ]] || {
        echo "Refusing to replace an unrelated bundle at $dest" >&2
        exit 1
    }
    mv "$dest" "$stage/previous.app"
fi
if ! mv "$bundle" "$dest"; then
    if [[ -e "$stage/previous.app" ]]; then mv "$stage/previous.app" "$dest"; fi
    exit 1
fi
printf 'Built %s\n' "$dest"
