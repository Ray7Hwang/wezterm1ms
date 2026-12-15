#!/usr/bin/env bash
# wezterm1ms: turns the output of `cargo build --profile dist -p wezterm-gui`
# into the portable wezterm-gui.exe and WezTerm-windows-x64-setup.exe.
#
#   bash ci/pack-windows.sh <cargo output folder> <output folder>
set -euo pipefail
export MSYS_NO_PATHCONV=1

BIN=${1:?cargo output folder}
OUT=${2:?output folder}
ASSETS=assets/windows
mkdir -p "$OUT"

# The program finds itself by the name wezterm-gui.exe, so that name has to stay
"$BIN/wezterm-gui.exe" __pack-runtime "$OUT/wezterm-gui.exe" \
  "conpty.dll=$ASSETS/conhost/conpty.dll" \
  "OpenConsole.exe=$ASSETS/conhost/OpenConsole.exe" \
  "libEGL.dll=$ASSETS/angle/libEGL.dll" \
  "libGLESv2.dll=$ASSETS/angle/libGLESv2.dll" \
  "LICENSE_MAPLE_MONO.txt=assets/fonts/LICENSE_MAPLE_MONO.txt" 2>&1 | cat

VERSION=$("$OUT/wezterm-gui.exe" --version | tr -d '\r' | cut -d' ' -f2)
echo "version: $VERSION"
[ "$VERSION" = "$(bash ci/tag-name.sh)" ] || { echo "unexpected version" >&2; exit 1; }

iscc.exe /Q "/DMyAppVersion=$VERSION" "/DSourceExe=$(cygpath -aw "$OUT/wezterm-gui.exe")" \
  "/O$(cygpath -aw "$OUT")" ci/wezterm1ms-setup.iss
ls -l "$OUT"
