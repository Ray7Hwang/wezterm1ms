---
tags:
  - appearance
---
# `window_glass = 0`

Windows only: how much of the wallpaper is seen through what is around the
cards ([content_card_gap](content_card_gap.md), without which this does
nothing), 0 to 1. The wallpaper is blurred, and toned down where it would make
the text hard to read; other windows in between aren't seen.

The cards let through as much of it as
[window_background_opacity](window_background_opacity.md) says.

Unlike [win32_system_backdrop](win32_system_backdrop.md) this doesn't need
"Transparency effects" in the settings of Windows.

```lua
config.window_glass = 0.2
config.window_background_opacity = 0.92
```
