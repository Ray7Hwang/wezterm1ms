---
tags:
  - tab_bar
---
# `show_settings_button_in_tab_bar = false`

When set to `true`, the tab bar displays a settings button, a gear, at its
right end: after the right status and before the integrated window buttons
of [window_decorations](window_decorations.md). It is drawn in the colors of
the new tab button (`new_tab` and `new_tab_hover` in
[colors.tab_bar](../../appearance.md#tab-bar-appearance--colors)).

Clicking it emits the [settings-button-click](../window-events/settings-button-click.md)
event. Unless a handler returns `false`, a left click opens the
[command palette](../keyassignment/ActivateCommandPalette.md).

Defaults to `false`.

```lua
config.show_settings_button_in_tab_bar = true

wezterm.on('settings-button-click', function(window, pane, button, default_action)
  window:perform_action(wezterm.action.ShowLauncher, pane)
  return false
end)
```
