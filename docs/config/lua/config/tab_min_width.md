---
tags:
  - tab_bar
---
# `tab_min_width`

Specifies the minimum width of a tab in the tab bar when using fancy tab
mode, in cells of the [window_frame](window_frame.md) font. It is the
width of the whole tab, with its icon, padding and close button; a tab
with a shorter title is padded at the end and its close button stays at
the right edge of the tab. It is ignored when using retro tab mode.

The minimum holds while all the tabs fit in the tab bar. When they don't,
the tabs share the bar and may get narrower than this.

Defaults to 0: a tab is as narrow as its title.

```lua
config.tab_min_width = 20
```
