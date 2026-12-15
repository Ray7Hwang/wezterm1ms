---
tags:
  - appearance
---
# `content_card_gap = 0`

Draws the terminal, and the panel of the [sidebar](file_sidebar.md) when it
shows, as cards with rounded corners and a thin outline, lying on the color
of the tab bar. This is how far the cards are from the edges of the window
and from each other, in pixels at 96 dpi.

Split panes share one card. The default, 0, lets the terminal fill the
window.

`content_card_radius` is the radius of the corners, 10 by default.
[ui_colors](ui_colors.md) sets the colors of the outline and of the panel.

```lua
config.content_card_gap = 8
config.content_card_radius = 10
```
