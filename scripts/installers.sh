#!/usr/bin/env bash
# Builds the installers on a Mac and puts them into installers/.
# A new build replaces the old file of its system, and only once it has worked.
#   scripts/installers.sh          all systems
#   scripts/installers.sh macos    only one
# The version is the one in Cargo.toml.
set -euo pipefail
cd "$(dirname "$0")/.."

export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
export LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 CI=true
export MACOSX_DEPLOYMENT_TARGET=12.0
# Keeps the name of the user out of the program.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p installers
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Puts a finished file in the place of all older ones of the same system.
publish() {
  local name="Sigma-$version-$2"
  mv "$1" "installers/$name"
  find installers -maxdepth 1 -type f -name "Sigma-*$2" ! -name "$name" -delete
}

macos() {
  local target=aarch64-apple-darwin app="$work/dmg/Sigma.app"
  cargo build --release --target "$target" --bin sigma
  cargo run --release --target "$target" --example icon -- "$work/icon.png"

  local set="$work/Sigma.iconset" size
  mkdir -p "$set" "$app/Contents/MacOS" "$app/Contents/Resources"
  for size in 16 32 128 256 512; do
    sips -z $size $size "$work/icon.png" --out "$set/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) "$work/icon.png" --out "$set/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$set" -o "$app/Contents/Resources/Sigma.icns"

  cp "target/$target/release/sigma" "$app/Contents/MacOS/sigma"
  sed "s/@VERSION@/$version/g" assets/Info.plist >"$app/Contents/Info.plist"
  plutil -lint -s "$app/Contents/Info.plist"
  # There is no paid certificate: an ad hoc signature.
  codesign --force --sign - "$app"
  codesign --verify --strict "$app"

  ln -s /Applications "$work/dmg/Applications"
  hdiutil create -quiet -volname Sigma -srcfolder "$work/dmg" -format UDZO "$work/Sigma.dmg"
  publish "$work/Sigma.dmg" macOS.dmg
}

for system in "${@:-all}"; do
  case "$system" in
    all | macos) macos ;;
    *) echo "Unknown system: $system" >&2; exit 1 ;;
  esac
done
ls -lh installers
