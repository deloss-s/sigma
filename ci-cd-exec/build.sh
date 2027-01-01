#!/usr/bin/env bash
# Builds the installer on this Mac and puts it into installers/. Nothing is pushed.
#   ci-cd-exec/build.sh
# 1. Installs the tools that are missing.
# 2. Deletes the build that is there, whatever it is.
# 3. Builds a new one from main as it is in this folder.
# 4. Cleans up. What makes the next build fast stays: downloaded packages and compiled libraries.
#
# push.sh reads this file too, for the settings and the functions.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export PATH="/opt/homebrew/bin:$PATH"
# Without a UTF-8 locale makensis crashes. With CI set, nothing asks Finder to arrange the window of
# the .dmg, which can keep a build waiting forever.
export LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 CI=true

# ---- this project ----
platforms="macos"
version_file=Cargo.toml
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$version_file" | head -1)
installer() { echo "Sigma-$version-macOS.dmg"; }
# Not in the app.
not_in_app=(':!*.md' ':!docs' ':!scripts' ':!tests')

tools() {
  rust aarch64-apple-darwin
  export MACOSX_DEPLOYMENT_TARGET=12.0
  # Keeps the name of the user out of the program.
  export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
}

# The app itself is always compiled anew, the libraries stay.
clean() {
  cargo clean -q --release --target aarch64-apple-darwin -p sigma 2>/dev/null || true
}

build_macos() {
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
  publish "$work/Sigma.dmg" macos
}

# ---- the same in every project with installers ----
fail() { echo "$1" >&2; exit 1; }
say() { printf '\n== %s\n' "$1"; }

[ -n "$version" ] || fail "This project has no version"

# For every installer: the commit it was built from.
state="$(git rev-parse --absolute-git-dir)/ci-cd-exec"
mkdir -p "$state"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# <program> <Homebrew package>, and so on: installs the packages whose program is not there.
brew_tools() {
  xcode-select -p >/dev/null 2>&1 || {
    xcode-select --install || true
    fail "Command Line Tools are missing: finish the installation that has just opened, then run this again"
  }
  command -v brew >/dev/null || fail "Install Homebrew first: https://brew.sh"
  local packages=""
  while [ $# -gt 0 ]; do
    command -v "$1" >/dev/null 2>&1 || packages="$packages $2"
    shift 2
  done
  [ -n "$packages" ] || return 0
  say "Installing$packages"
  # shellcheck disable=SC2086
  brew install $packages
}

# Rust with the given targets.
rust() {
  brew_tools /opt/homebrew/opt/rustup/bin/rustup rustup
  export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
  local target
  rustup default >/dev/null 2>&1 || rustup default stable
  for target in "$@"; do
    rustup target list --installed | grep -x "$target" >/dev/null || rustup target add "$target"
  done
}

# Puts a finished file into installers/.
publish() { # <built file> <platform>
  local to
  to=$(installer "$2")
  mkdir -p installers
  cp "$1" "installers/$to.part"
  mv "installers/$to.part" "installers/$to"
  echo "$built_from" >"$state/$to"
}

extension() {
  case $1 in macos) echo dmg ;; windows) echo exe ;; android) echo apk ;; esac
}

build() { # [platform]...
  local platform
  [ $# -gt 0 ] || set -- $platforms
  for platform in "$@"; do
    case " $platforms " in *" $platform "*) ;; *) fail "Unknown platform: $platform. There are: $platforms" ;; esac
  done
  built_from=$(git rev-parse HEAD)
  if [ -n "$(git status --porcelain)" ]; then
    echo "Also in this build: changes that are not committed yet"
    built_from=uncommitted
  fi
  tools "$@"

  say "Deleting the old build"
  for platform in "$@"; do
    find installers -maxdepth 1 -type f -name "*.$(extension "$platform")" -print -delete 2>/dev/null || true
  done
  # Also when the build fails or is stopped.
  trap 'rm -rf "$work"; clean' EXIT
  clean
  for platform in "$@"; do
    say "Building $(installer "$platform")"
    "build_$platform"
  done
}

# push.sh needs only what is above.
[ "${BASH_SOURCE[0]}" = "$0" ] || return 0

[ "$(git branch --show-current)" = main ] || fail "Switch to main first"
build "$@"
say "Done: $version"
ls -lh installers
