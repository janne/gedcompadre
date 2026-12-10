#!/usr/bin/env bash
# Bygger Gedcompadre-macOS-arm64.zip lokalt, som CI tidigare gjorde.
# Med --upload laddas paketet upp till den senaste releasen på GitHub
# (eller till taggen som anges, t.ex. --upload build-3).
set -euo pipefail
cd "$(dirname "$0")/../.."

cargo build --release --locked

dist=target/mac-dist
rm -rf "$dist"
contents=$dist/Gedcompadre.app/Contents
mkdir -p "$contents/MacOS" "$contents/Resources" "$dist/skills"
install -m 755 target/release/gedcompadre "$contents/MacOS/Gedcompadre"
cp packaging/macos/Info.plist "$contents/"
cp src/icons/Gedcompadre.icns "$contents/Resources/"
codesign --force --sign - "$dist/Gedcompadre.app"
codesign --verify --strict "$dist/Gedcompadre.app"
install -m 755 target/release/ged "$dist/ged"
cp packaging/README.md "$dist/README.md"
cp -R skills/gedcompadre "$dist/skills/"
(cd "$dist" && zip -qr Gedcompadre-macOS-arm64.zip Gedcompadre.app ged skills README.md)
package=$dist/Gedcompadre-macOS-arm64.zip
unzip -tq "$package"
echo "Byggde $package"

if [[ "${1:-}" == "--upload" ]]; then
  tag=${2:-$(gh release view --json tagName --jq .tagName)}
  gh release upload "$tag" "$package" --clobber
  echo "Laddade upp till release $tag"
fi
