#!/usr/bin/env bash
# Installs or upgrades wezterm1ms, run from the Terminal app of macOS:
#
#   curl -fsSL https://raw.githubusercontent.com/Ray7Hwang/wezterm1ms/custom/install-macos.sh | bash
#   curl -fsSL <the same> | bash -s -- --version v20261215     # a certain release
#   curl -fsSL <the same> | bash -s -- --dir ~/Applications    # another folder
#
# For Macs with Apple silicon. Downloads the package from GitHub Releases,
# verifies its SHA-256 and puts the app into Applications. The app is not notarized by Apple; it
# opens anyway, as files downloaded by curl don't get the quarantine flag.
# Messages are in Chinese or English, by the language of the system. The bash
# of macOS is 3.2: next to Chinese text, variables have to be written ${name}.
set -euo pipefail

case "$(defaults read -g AppleLanguages 2>/dev/null | sed -n 2p)" in
  *zh*) ZH=1 ;;
  *) ZH= ;;
esac
say() { if [ -n "$ZH" ]; then echo "$1"; else echo "$2"; fi; }   # say <Chinese> <English>
fail() { say "安裝失敗：$1" "Installation failed: $2" >&2; exit 1; }

# All in a function, so that a script cut off while downloading does nothing
main() {
  local releases=https://github.com/Ray7Hwang/wezterm1ms/releases
  local base=$releases/latest/download
  local dest=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --version)  base=$releases/download/${2:?version}; shift 2 ;;
      --dir)      dest=${2:?folder}; shift 2 ;;
      --base-url) base=${2:?address}; shift 2 ;;   # for tests
      *) fail "不認得的參數 $1" "unknown argument $1" ;;
    esac
  done

  [ "$(uname -s)" = Darwin ] || fail "只能在 macOS 上執行" "this script is for macOS"
  # Not uname -m: a terminal running under Rosetta says x86_64
  [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ] \
    || fail "只支援 Apple 晶片（M 系列）的 Mac，不支援 Intel Mac" "only Macs with Apple silicon are supported, not Intel Macs"

  if [ -z "$dest" ]; then
    if [ -w /Applications ]; then dest=/Applications; else dest=$HOME/Applications; fi
  fi
  mkdir -p "$dest"
  local app=$dest/WezTerm.app
  if pgrep -f "$app/Contents/MacOS/wezterm-gui" >/dev/null 2>&1; then
    fail "WezTerm 正在執行。先結束它（Cmd+Q），再到系統內建的「終端機」執行這行指令" \
      "WezTerm is running. Quit it (Cmd+Q), then run this command in the Terminal app of macOS"
  fi

  # On the same disk as the destination, so that installing is just a rename
  work=$(mktemp -d "$dest/.wezterm-install.XXXXXX")
  trap 'rm -rf "$work"' EXIT

  local archive=WezTerm-macos-aarch64.tar.gz expected actual
  say "下載 ${archive} ..." "Downloading $archive ..."
  curl -fsSL -o "$work/SHA256SUMS.txt" "$base/SHA256SUMS.txt" \
    || fail "找不到這個版本：$base" "no such release: $base"
  expected=$(awk -v n="$archive" '$2 == n {print $1}' "$work/SHA256SUMS.txt")
  [ -n "$expected" ] || fail "這個版本沒有 macOS 安裝包" "this release has no macOS package"
  curl -fL --progress-bar -o "$work/$archive" "$base/$archive" \
    || fail "下載沒有完成" "the download did not finish"
  actual=$(shasum -a 256 "$work/$archive" | awk '{print $1}')
  [ "$actual" = "$expected" ] \
    || fail "下載的檔案和公布的 SHA-256 不一致" "the SHA-256 of the download does not match"

  tar -xzf "$work/$archive" -C "$work"
  codesign --verify --deep --strict "$work/WezTerm.app" \
    || fail "App 的簽章不完整，檔案可能損壞" "the signature of the app is broken, the file may be damaged"
  xattr -dr com.apple.quarantine "$work/WezTerm.app" 2>/dev/null || true

  if [ -e "$app" ]; then
    mv "$app" "$work/old.app" 2>/dev/null \
      || fail "換不掉舊的 ${app}。把它拖到垃圾桶，再執行一次這行指令" \
        "cannot replace the old $app. Move it to the Trash, then run this command again"
  fi
  if ! mv "$work/WezTerm.app" "$app"; then
    [ ! -e "$work/old.app" ] || mv "$work/old.app" "$app"
    fail "無法寫入 $dest" "cannot write to $dest"
  fi

  # Register the bundle and refresh macOS Services so Finder picks up the
  # right-click menu entries immediately after install or upgrade.
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app" >/dev/null 2>&1 || true
  /System/Library/CoreServices/pbs -update >/dev/null 2>&1 || true

  local version
  version=$("$app/Contents/MacOS/wezterm" --version)
  say "已安裝：${app}（${version}）" "Installed: $app ($version)"
  say "開啟：open \"$app\"" "To open it: open \"$app\""
}

main "$@"
