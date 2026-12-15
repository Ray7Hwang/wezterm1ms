# `settings-button-click`

The `settings-button-click` event is emitted when the user clicks on the
settings button in the tab bar, the gear that
[show_settings_button_in_tab_bar](../config/show_settings_button_in_tab_bar.md)
adds before the window buttons.

The event parameters are the same as those of
[new-tab-button-click](new-tab-button-click.md):

* a [`window` object](../window/index.md) that represents the gui window
* a [`pane` object](../pane/index.md) that represents the active pane in the window
* which mouse button was clicked: `"Left"`, `"Right"` or `"Middle"`
* a [KeyAssignment](../keyassignment/index.md) which encodes the default,
  built-in action that wezterm will take: the
  [command palette](../keyassignment/ActivateCommandPalette.md) for the left
  button, `nil` for the others

If you return `false` then you will prevent wezterm from carrying out its
default action.

```lua
wezterm.on('settings-button-click', function(window, pane, button, default_action)
  if button == 'Left' then
    window:perform_action(wezterm.action.ShowLauncher, pane)
  end
  return false
end)
```
