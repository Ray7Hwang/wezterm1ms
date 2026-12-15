---
title: wezterm.system_fonts
tags:
 - font
---
# `wezterm.system_fonts([refresh])`

Returns the font families installed on macOS, sorted by name; an empty
table on other systems. The list is made once and kept, as that means
looking at every font; pass `true` to make it again, after a font was
installed.

Each entry is a table with:

* `family` - the name to pass to [wezterm.font](font.md)
* `localized_name` - the name in the language of the system, or `family`
* `monospace` - whether the font says that it is monospaced
* `chinese` - whether it has Chinese characters
* `user_installed` - false for the fonts that come with macOS

```lua
local wezterm = require 'wezterm'
for _, font in ipairs(wezterm.system_fonts()) do
  if font.monospace then
    wezterm.log_info(font.family)
  end
end
```
