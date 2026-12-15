---
tags:
  - spawn
---
# `new_window_at_mouse_cursor = false`

{{since('nightly')}}

Only on Windows. When set to `true`, a new window that isn't given a position opens
centered on the mouse cursor, and is kept inside the work area (the
screen without the taskbar) of the monitor that the cursor is on. With
several monitors, the window opens on the one you just clicked on, for
example to open WezTerm from the start menu, the taskbar or the context
menu of a folder.

When it is `false`, the system picks the position, cascading new
windows from the top left of the primary monitor.

Windows given a position are not affected: `wezterm start --position`,
the `position` of `wezterm.mux.spawn_window`, and tabs torn off a window.

```lua
config.new_window_at_mouse_cursor = true
```
