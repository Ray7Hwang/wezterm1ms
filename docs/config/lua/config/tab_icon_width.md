---
tags:
  - tab_bar
---
# `tab_icon_width`

Gives the icon at the start of a tab's title, its first character, a slot
of this many cells of the [window_frame](window_frame.md) font, with the
icon centered in it, when using fancy tab mode. It is ignored when using
retro tab mode.

Icons come from whichever font has them, and they are not all as wide: a
symbol from a fallback font, a Nerd Font icon and a color emoji each have
their own width. Without a slot, a tab changes width with its icon, and a
spinning icon makes its tab, and every tab after it, grow and shrink with
each frame.

An icon wider than the slot takes its own width. A title that starts with
an ASCII character has no icon, and nothing changes for it.

Defaults to 0: icons are as wide as they are.

```lua
config.tab_icon_width = 1.75
```
