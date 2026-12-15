# `window:get_position()`

Returns where the window is on the screen, as a Lua table with the fields
`x` and `y`: the top left pixel of the whole window, its frame included.

They are counted from the top left of the virtual screen, the area that all
the monitors cover, as the `position` of
[wezterm.mux.spawn_window](../wezterm.mux/spawn_window.md) with the origin
`ScreenCoordinateSystem` is. That corner is not the top left of the primary
monitor if there is a monitor to the left of it, or above it. So a window can
be put back where it was:

```lua
local pos = window:get_position()
-- later
wezterm.mux.spawn_window {
  position = { x = pos.x, y = pos.y, origin = 'ScreenCoordinateSystem' },
}
```

Returns `nil` if the window is minimized. It is only implemented on Windows;
elsewhere it returns `nil`.

See also [window:get_dimensions()](get_dimensions.md) for the size, and
whether the window is maximized.
