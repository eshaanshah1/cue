#!/usr/bin/env bash
# Builds Cue.app into ./build: the release binary, Info.plist (LSUIElement, so no Dock icon),
# the app icon and, when it's there, google-oauth.json (git-ignored; without it Google sign-in
# is unavailable and Cue offers macOS Calendar). Signed ad hoc. A bundle is what Open at Login
# and the calendar permission prompt need.
#
#   scripts/bundle.sh            build build/Cue.app
#   scripts/bundle.sh --install  also copy it to /Applications and open it
#   scripts/bundle.sh --help
#
# Builds with the toolchain in rust-toolchain.toml (the session's RUSTUP_TOOLCHAIN is unset).
# Set CARGO_TARGET_DIR to build elsewhere; extra cargo flags go in CARGO_FLAGS
# (e.g. CARGO_FLAGS="--features snapshot" keeps --snapshot working in the release app).

set -u

main() {
  local install=0
  for arg in "$@"; do
    case "$arg" in
      --install) install=1 ;;
      -h|--help) sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//'; return 0 ;;
      *) echo "unknown option: $arg (see --help)" >&2; return 2 ;;
    esac
  done

  local root
  root="$(cd "$(dirname "$0")/.." && pwd)"
  cd "$root" || return 1
  local target="${CARGO_TARGET_DIR:-$root/target}"

  echo "  Building release binary…"
  # shellcheck disable=SC2086
  if ! env -u RUSTUP_TOOLCHAIN CARGO_TARGET_DIR="$target" cargo build --release ${CARGO_FLAGS:-}; then
    echo "  ✗ cargo build failed" >&2
    return 1
  fi

  local app="build/Cue.app"
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp "$target/release/Cue" "$app/Contents/MacOS/Cue"
  strip -x "$app/Contents/MacOS/Cue"
  cp Resources/Info.plist "$app/Contents/Info.plist"
  cp Resources/Cue.icns "$app/Contents/Resources/Cue.icns"
  if [ -f google-oauth.json ]; then
    cp google-oauth.json "$app/Contents/Resources/google-oauth.json"
  else
    echo "  ! google-oauth.json not found: Google sign-in will be unavailable" >&2
  fi
  if ! codesign --force --sign - "$app" >/dev/null 2>&1; then
    echo "  ✗ codesign failed" >&2
    return 1
  fi
  echo "  ✓ Built $root/$app ($(du -sh "$app" | cut -f1))"

  if [ "$install" = 1 ]; then
    pkill -x Cue >/dev/null 2>&1
    rm -rf /Applications/Cue.app
    ditto "$app" /Applications/Cue.app
    open /Applications/Cue.app
    echo "  ✓ Installed /Applications/Cue.app"
  fi
  return 0
}

main "$@"
