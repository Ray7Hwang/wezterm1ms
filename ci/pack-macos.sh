#!/usr/bin/env bash
# wezterm1ms: turns the output of `cargo build --profile dist` into
# WezTerm-macos-aarch64.tar.gz, which install-macos.sh downloads.
#
#   bash ci/pack-macos.sh <cargo output folder> <output folder>
#
# No Apple account: the app is signed with a self-signed certificate when
# SELFSIGN_P12 (base64) and SELFSIGN_PW are set. All releases have to use the
# same certificate, as macOS remembers the permissions given to the app by it.
# Otherwise the signature is ad-hoc, and permissions are lost on each upgrade.
set -euo pipefail

BIN=${1:?cargo output folder}
OUT=${2:?output folder}
ENT=ci/macos-entitlement.plist
WORK=$(mktemp -d)
APP=$WORK/WezTerm.app
KC=
cleanup() {
  [ -z "$KC" ] || security delete-keychain "$KC" || true
  rm -rf "$WORK"
}
trap cleanup EXIT

# ---- the bundle, as the darwin part of ci/deploy.sh does it
cp -R assets/macos/WezTerm.app "$APP"
rm -f "$APP"/*.dylib
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp -R assets/shell-integration/* "$APP/Contents/Resources/"
cp -R assets/shell-completion "$APP/Contents/Resources/"
cp assets/fonts/LICENSE_MAPLE_MONO.txt "$APP/Contents/Resources/"
tic -xe wezterm -o "$APP/Contents/Resources/terminfo" termwiz/data/wezterm.terminfo
for bin in wezterm wezterm-mux-server strip-ansi-escapes wezterm-gui; do
  cp "$BIN/$bin" "$APP/Contents/MacOS/$bin"
done
# 20261215-160007-daf0a1ef -> 20261215.160007
VERSION=$(bash ci/tag-name.sh)
SHORT=$(echo "$VERSION" | awk -F- '{print $1 "." $2}')
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $SHORT" \
  -c "Set :CFBundleVersion $SHORT" "$APP/Contents/Info.plist"

# ---- the signature
IDENTITY=${CODESIGN_IDENTITY:--}
KC_ARGS=()
if [ -n "${SELFSIGN_P12:-}" ]; then
  KC=$WORK/sign.keychain-db
  pw=$(openssl rand -hex 16)
  echo "$SELFSIGN_P12" | base64 --decode > "$WORK/sign.p12"
  security create-keychain -p "$pw" "$KC"
  security set-keychain-settings -lut 3600 "$KC"
  security unlock-keychain -p "$pw" "$KC"
  security import "$WORK/sign.p12" -k "$KC" -P "$SELFSIGN_PW" -T /usr/bin/codesign >/dev/null
  rm -f "$WORK/sign.p12"
  security set-key-partition-list -S apple-tool:,apple: -s -k "$pw" "$KC" >/dev/null
  # Not trusted by the system, so without -v it is listed and with -v it isn't
  IDENTITY=$(security find-identity -p codesigning "$KC" | awk '/\)/ {print $2; exit}')
  [ -n "$IDENTITY" ] || { echo "no signing identity in SELFSIGN_P12" >&2; exit 1; }
  KC_ARGS=(--keychain "$KC")
  # Before macOS 27, codesign also wants the keychain in the search list.
  # Deleting the keychain takes it off the list again.
  # shellcheck disable=SC2046
  security list-keychains -d user -s "$KC" $(security list-keychains -d user | tr -d '"' | xargs)
fi
xattr -cr "$APP"
sign() {
  codesign --force --entitlements "$ENT" ${KC_ARGS[@]+"${KC_ARGS[@]}"} --sign "$IDENTITY" "$1"
}
for bin in wezterm wezterm-mux-server strip-ansi-escapes wezterm-gui; do
  sign "$APP/Contents/MacOS/$bin"
done
sign "$APP"
codesign --verify --deep --strict "$APP"
REQ=$(codesign -d -r- "$APP" 2>&1 | grep 'designated =>')
echo "$REQ"
if [ "$IDENTITY" != - ] && ! echo "$REQ" | grep -q 'certificate leaf'; then
  echo "the signature does not refer to the certificate" >&2
  exit 1
fi

# ---- the archive
mkdir -p "$OUT"
COPYFILE_DISABLE=1 tar -czf "$OUT/WezTerm-macos-aarch64.tar.gz" -C "$WORK" WezTerm.app
[ "$(lipo -archs "$APP/Contents/MacOS/wezterm-gui")" = arm64 ] || { echo "not an arm64 build" >&2; exit 1; }
echo "version: $VERSION"
ls -l "$OUT"
