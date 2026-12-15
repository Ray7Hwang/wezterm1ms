# `ToggleFileSidebar`

Shows or hides the [sidebar](../config/file_sidebar.md), like the button
next to the window buttons in the tab bar.

```lua
local wezterm = require 'wezterm'

config.keys = {
  {
    key = 'e',
    mods = 'SHIFT|CTRL',
    action = wezterm.action.ToggleFileSidebar,
  },
}
```
