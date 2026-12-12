#!/usr/bin/env bash
# Bygger Gedcompadre-macOS-arm64.zip lokalt och installerar versionen:
#   appen i /Applications, ged och disged i ~/.local/bin och AI-skillen i ~/.agents/skills.
#
#   --no-install      bygg bara paketet
#   --upload [TAGG]   ladda upp paketet till senaste releasen eller angiven tagg
set -euo pipefail
cd "$(dirname "$0")/../.."

install=true
upload=false
tag=
while (($#)); do
  case $1 in
    --no-install) install=false ;;
    --upload)
      upload=true
      if [[ ${2:-} && $2 != --* ]]; then
        tag=$2
        shift
      fi
      ;;
    *)
      echo "Okänt argument: $1" >&2
      exit 2
      ;;
  esac
  shift
done

cargo build --release --locked

dist=target/mac-dist
rm -rf "$dist"
app=$dist/Gedcompadre.app
contents=$app/Contents
mkdir -p "$contents/MacOS" "$contents/Resources" "$dist/skills"
install -m 755 target/release/gedcompadre "$contents/MacOS/Gedcompadre"
cp packaging/macos/Info.plist "$contents/"
cp src/icons/Gedcompadre.icns "$contents/Resources/"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
install -m 755 target/release/ged "$dist/ged"
install -m 755 target/release/disged "$dist/disged"
cp packaging/README.md "$dist/README.md"
cp -R skills/gedcompadre "$dist/skills/"
(cd "$dist" && zip -qr Gedcompadre-macOS-arm64.zip Gedcompadre.app ged disged skills README.md)
package=$dist/Gedcompadre-macOS-arm64.zip
unzip -tq "$package"
echo "Byggde $package"

if $install; then
  rm -rf /Applications/Gedcompadre.app
  cp -R "$app" /Applications/
  mkdir -p ~/.local/bin ~/.agents/skills
  install -m 755 "$dist/ged" ~/.local/bin/ged
  install -m 755 "$dist/disged" ~/.local/bin/disged
  rm -rf ~/.agents/skills/gedcompadre
  cp -R "$dist/skills/gedcompadre" ~/.agents/skills/
  echo "Installerade /Applications/Gedcompadre.app, ~/.local/bin/ged, ~/.local/bin/disged och ~/.agents/skills/gedcompadre"
fi

if $upload; then
  tag=${tag:-$(gh release view --json tagName --jq .tagName)}
  gh release upload "$tag" "$package" --clobber
  echo "Laddade upp till release $tag"
fi
