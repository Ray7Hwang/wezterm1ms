---
tags:
  - appearance
---
# `file_sidebar = true`

Shows a sidebar on the right of the window, below the tab bar: a narrow
strip of view buttons along the edge, like the activity bar of an editor,
and next to it a panel with the chosen view. A button in the tab bar, next
to the window buttons, shows and hides the whole sidebar; a new window
starts with it hidden unless `file_sidebar_visible` is true.

The icons of the sidebar are
[Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons).
Its texts are in the language of [ui_language](ui_language.md).

The sidebar's text is in the font of the tab bar (see `window_frame`), a
size smaller: 8/9 of the tab bar's size, 12 for 13.5, so that the sidebar
stays second to the terminal. `file_sidebar_font` and
`file_sidebar_font_size` set others; the icons, rows and strip grow and
shrink with the size.

The first view is the files of the active pane's working directory. The panel follows the active
pane: switching tabs or panes, or `cd` in the shell, shows another
directory. The working directory comes from the shell, with
[OSC 7](../../../shell-integration.md#osc-7-escape-sequence-to-set-the-working-directory).

In the panel:

* As in the explorer of an editor, files with changes in git show in the
  color of their status, with a letter at the end of the row: `M`
  modified, `A` added, `U` untracked, `R` renamed, `D` deleted, `C` in
  conflict. A folder with changes in it shows in the color of the most
  important of them, with a dot. Repositories nested up to three levels
  below the directory count too. `git status` runs in the background, at
  most every 4 seconds while the panel shows, and again on refresh.
* A click on a folder expands or collapses it.
* Dragging a file or folder drags it out as from the file manager: dropped
  on the terminal, its path is pasted, quoted as
  [quote_dropped_files](quote_dropped_files.md) says; it can also be dropped
  on another program, such as a chat box in a browser, or on a folder.
* A double click shows the file or folder in the file manager, selected.
* The buttons at the end of a row under the mouse paste its path into the
  active pane, or show it in the file manager.
* The buttons in the header show hidden files, collapse all folders, and
  read the directories again. A click on the name of the directory shows it
  in the file manager.
* The left edge of the panel can be dragged to make it wider or narrower.

The second view is a small chat with an AI about what goes on in the
active pane. A question goes to the program in `file_sidebar_ai_command`
with the conversation so far and what the `sidebar-ai-context` event
returns (a JSON string; without a handler, the pane's directory, title,
foreground process and its last 120 lines), so the AI sees what came of
the commands it gave before. The commands of an answer show as cards:
"fill in" puts one on the command line of the active pane through the
`sidebar-ai-fill` event `(window, pane, cmd, desc)` (without a handler, it
is pasted), without pressing Enter. While the input box has the keyboard,
keys that are no key assignment and the input method's text go to it;
Escape or a click on the terminal gives the keyboard back.

The third view keeps commands to put into the terminal, in groups, like
the snippets of Termius. The groups for the environment of the active pane
(`linux`, `gitbash`, `pwsh`, `macos`: a remote domain, or ssh or wsl in
front, is `linux`) come first and open; those for others are behind one
folded row at the end. A line below the search box names the pane the
commands go to. A click on a
command fills it in on the pane's command line, through the
`sidebar-ai-fill` event as the AI's cards do; the buttons of a row run it
(Enter after it), fill it in, copy it or edit it. A command for another
environment wants a second click. The `+` button and the edit button open
a form in the panel: name, group, the group's environment, the command
(several lines are fine; Ctrl+Enter saves) and whether the command palette
of the Lua config runs it at once. The search box looks in names, commands
and groups; Up and Down choose, Enter fills in.

The fourth view keeps hosts to log in to with ssh, in groups, with their
address, port, user, password, private key and its passphrase, system and
local forwards. A double click, or Enter in the search box, connects in a
new tab titled with the host's name; the buttons of a row connect in a new
tab, in a split of the active pane, or in the active pane itself (the ssh
command is typed into its shell), or edit the host. When ssh asks for the
password or the key's passphrase, it is typed in, once: asked again, it was
wrong, and the user takes over. A host that is connected shows the tab it
is in, "Here" when it is in the active pane; a double click on it goes
there instead of connecting again. The ssh program is
`file_sidebar_ssh_program`, `ssh` on the PATH by default. Unknown host keys
are accepted the first time (`StrictHostKeyChecking=accept-new`).

The commands and the hosts are files in `file_sidebar_data_dir`
(`~/.wezterm-sidebar` by default): `snippets.json` and `hosts.json`, with
the private keys of the hosts, in `keys/` by convention, a `key_file`
relative to the directory. The passwords are in `hosts.json` as they are:
keep the directory where only you can read it. The views write the files
when something is saved or deleted, the version before kept as `*.bak`,
and read them again when they change on disk.

The fifth view, its button at the bottom of the strip, is the settings.
What it shows comes from the Lua config's `sidebar-settings` event,
`(window, pane, request)`, the request JSON such as `{"op": "state"}` or
`{"op": "theme", "value": "dark"}` for what was clicked or typed; it
returns, as JSON, sections of rows: choices, buttons, a box to type into,
lines of text, and a message (see `sidebar/settings.rs`). Without a
handler the view says so. The settings button of the tab bar shows this
view, unless a `settings-button-click` handler returns false. The Lua
window object's `show_sidebar(view, toggle)` shows a view, `files`, `ai`,
`snippets`, `hosts` or `settings`, for a key binding:

```lua
config.keys = {
  { key = ',', mods = 'CTRL|SHIFT', action = wezterm.action_callback(function(window, pane)
    window:show_sidebar('settings', true)   -- true: hide the panel if it shows settings
  end) },
}
```

While a search box or a field of a form has the keyboard, keys that are no
key assignment go to it, and so does the input method's text; Escape, a
click elsewhere in the sidebar or a click on the terminal gives the
keyboard back.

Only clicks show and hide things; nothing goes away by itself. The button
in the tab bar (or `ToggleFileSidebar`) shows the sidebar with the panel
out, at the files the first time, and hides it again; the right part of its
icon is filled while the sidebar shows. A click on a view's button in the strip
shows that view, or puts the panel in when it is the one shown, leaving
the strip; a click on either brings the panel out again. The panel takes
its room from the terminal.

```lua
config.file_sidebar = true
-- Show the sidebar as soon as a window opens
config.file_sidebar_visible = true
-- The width of the panel, in pixels at 96 dpi
config.file_sidebar_width = 280
-- By default, the tab bar's font, a size smaller
config.file_sidebar_font = wezterm.font 'Segoe UI'
config.file_sidebar_font_size = 11
-- Small print, such as the titles of groups, is this much of it
config.file_sidebar_small_scale = 0.9
-- Where the commands and hosts are kept
config.file_sidebar_data_dir = 'D:/notes/sidebar'
-- On Windows, Git's ssh takes private keys wherever they are
config.file_sidebar_ssh_program = 'C:/Program Files/Git/usr/bin/ssh.exe'
```

With [content_card_gap](content_card_gap.md) the panel is a card next to
the terminal's, and [ui_colors](ui_colors.md) sets the colors.
`file_sidebar_strip_matches_tab_bar = true` then makes the strip of buttons
as wide as the fancy tab bar is high.

The [ToggleFileSidebar](../keyassignment/ToggleFileSidebar.md) key
assignment shows and hides the sidebar, like the button in the tab bar.

Dragging files out of the window is only implemented on Windows.
