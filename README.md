# wezterm1ms

**English** | [繁體中文](README.zh-TW.md) | [简体中文](README.zh-CN.md)

An improved build of [WezTerm](https://github.com/wezterm/wezterm) for Windows and macOS. Everything the original does, and all of its settings, still work; this page only lists what we added.

![wezterm1ms](docs/screenshots/wezterm1ms.png)

## Install

| System | Supported | Not supported |
|---|---|---|
| Windows | x64, Windows 10 1809 or later | ARM |
| macOS | Apple silicon (M series), macOS 11 or later | Intel |

These are the only two builds; there is none for Linux.

### Windows (x64)

Download one of these from [Releases](https://github.com/Ray7Hwang/wezterm1ms/releases/latest):

- **[WezTerm-windows-x64-setup.exe](https://github.com/Ray7Hwang/wezterm1ms/releases/latest/download/WezTerm-windows-x64-setup.exe)**: the installer, with a Start menu entry, an "Open WezTerm here" context menu and the `wezterm` command
- **[wezterm-gui.exe](https://github.com/Ray7Hwang/wezterm1ms/releases/latest/download/wezterm-gui.exe)**: portable, just double-click it (keep the file name)

The program has no paid code signing certificate. If "Windows protected your PC" shows up the first time, click "More info", then "Run anyway".

### macOS (Apple silicon)

Open the Terminal app that comes with macOS and paste this line:

```bash
curl -fsSL https://raw.githubusercontent.com/Ray7Hwang/wezterm1ms/custom/install-macos.sh | bash
```

- **To upgrade**, quit WezTerm and run the same line again
- Please use the command instead of downloading with a browser: the app is not notarized by Apple, so macOS blocks a copy that came from a browser. If yours is already blocked, run `xattr -dr com.apple.quarantine /Applications/WezTerm.app`
- The script verifies the SHA-256 of the download. To read it first, see [install-macos.sh](install-macos.sh)

An official WezTerm that is already installed gets replaced; your `~/.wezterm.lua` is left alone. Releases are built from this source by [GitHub Actions](.github/workflows/wezterm1ms-release.yml); when GitHub had no macOS runner (v20261215, v20261216), the macOS app was built on our own Mac from the same commit. The notes of each release say where its files come from.

## Tabs that work like a browser's

- Drag to reorder; drag a tab out for a new window, or into another window to merge, also across mixed regular and Retina screens
- Tabs are cards that share the width of the tab bar; long titles are shortened with "…"
- Tabs have their own context menu, which depends on what runs in them (a Claude Code tab can copy the command that resumes its session, for example)
- The close button takes a double click, so no tab is closed by accident; programs can report their state with OSC 7501 (Claude Code, Codex, pi and agy do), shown as an icon on the tab

## A quieter look

- The terminal and the sidebar are two cards on one calm background, with thin lines and a single accent color
- Eight themes, each light and dark: Pine (the default), Graphite, Neutral, Indigo, Termius, Tokyo Night, GitHub and Catppuccin, switched in the settings
- The interface is in English, Traditional Chinese (繁體中文) or Simplified Chinese (简体中文); English is the default, the others are in Settings → Appearance → Language

## Sidebar on the right

- **Files**: the file tree of the current tab's folder, with Git status
- **AI**: works with any OpenAI-compatible service; chats can be selected and copied, and command cards run with one click
- **Commands, hosts, settings**: your frequent commands one click away, a list of SSH hosts, and settings you change right in the window

## Ready to use

- Maple Mono NF CN is built in, with Chinese and Latin characters aligned; no font to install. On macOS the settings can switch to any installed font
- The first start creates `~/.wezterm.lua`, with font size 13 and colors that follow the light or dark mode of the system
- A window opens with the size of the last one, maximized if that was. The first time it is half as wide as the screen, in the golden ratio (1.618 : 1)
- Claude Code's input box and multiple-choice questions have their own colors, so they are easier to read

## On Windows

- A single exe: copy it over and it runs
- Draws with ANGLE by default and gives memory back when a window is closed, so it uses less overall
- New windows open at the mouse pointer and have a minimum size, and the candidate list of Chinese input methods no longer jumps around

---

Original documentation: <https://wezterm.org/> · License: MIT (see [LICENSE.md](LICENSE.md))
