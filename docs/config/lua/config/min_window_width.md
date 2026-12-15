---
tags:
  - appearance
---
# `min_window_width = 640`

{{since('nightly')}}

Only on Windows. The smallest width that a window can be resized to, in
pixels at 100% scaling: on a monitor scaled to 150% the default is 960
physical pixels. The width includes the window frame.

The limit applies however the window is resized: dragging its edges,
another program, or [window:set_inner_size()](../window/set_inner_size.md).
Maximizing and full screen are not affected.

When the configuration is reloaded with a larger minimum, open windows
that are smaller grow to it.

`0` removes the limit, leaving only the one of the system, which lets a
window shrink until little more than its buttons can be seen.

See also [min_window_height](min_window_height.md).

```lua
config.min_window_width = 800
config.min_window_height = 500
```
