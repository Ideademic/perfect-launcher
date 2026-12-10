#!/bin/sh
# Rebuild Assets.car from the Icon Composer source AppIcon.icon (needs Xcode 26+).
# The result is committed, so CI doesn't need a new Xcode.
set -e
cd "$(dirname "$0")"
out="$(mktemp -d)"
xcrun actool "$PWD/AppIcon.icon" --compile "$out" --platform macosx --minimum-deployment-target 11.0 \
  --app-icon AppIcon --output-partial-info-plist "$out/partial.plist" >/dev/null
cp "$out/Assets.car" Assets.car
rm -rf "$out"
echo "Updated src-tauri/icons/Assets.car"
