#!/bin/bash
# Test the real WebKit frontend and bundled CLI in a temporary host.
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=13.0
if [[ "${EMCRAFT_SKIP_BUILD:-0}" != 1 ]]; then app/build.sh; fi
root="$(mktemp -d)"
export CRAFT_TEST_DOMAIN="com.xingxingrealzyx.emcraft.tests.$(uuidgen)"
trap 'defaults delete "$CRAFT_TEST_DOMAIN" >/dev/null 2>&1 || true; rm -rf "$root"' EXIT
cp -R dist/EMCraft.app "$root/"
app="$root/EMCraft.app"
cp examples/series-load.emcraft "$app/Contents/Resources/"
# The cached bundle must contain the same benchmark, CLI and host release.
cmp "$app/Contents/Resources/guarded-patch-report.json" examples/guarded-patch-report.json
version=$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
[[ "$("$app/Contents/Helpers/emcraft" --version)" == "EMCraft $version" ]]
app/compile-swift.sh -swift-version 5 -warnings-as-errors -D WORKBENCH_TEST app/main.swift app/Solver.swift app/Appearance.swift tests/Workbench.swift -o "$app/Contents/MacOS/EMCraft"
# An offline stand-in records exactly what the app menu sent to the updater.
export CRAFT_TEST_UPDATER="$root/updater-request"
helper="$app/Contents/MacOS/craft-updater-gui"
[[ ! -e "$helper" && ! -L "$helper" ]]
cat >"$helper" <<'SH'
#!/bin/sh
set -eu
printf '%s %s %s\n' "$*" "$CRAFT_UI_THEME" "$CRAFT_UI_LANGUAGE" >"$CRAFT_TEST_UPDATER"
SH
chmod 700 "$helper"
codesign -f -s - "$helper"
codesign -f -s - "$app"
CRAFT_APPEARANCE_SEED=1 "$app/Contents/MacOS/EMCraft"
CRAFT_APPEARANCE_SEED=0 "$app/Contents/MacOS/EMCraft"
