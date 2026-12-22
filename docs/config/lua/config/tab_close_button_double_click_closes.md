---
tags:
  - tab_bar
  - close
---
# `tab_close_button_double_click_closes`

When you click the close button of a tab whose processes are not all in
[skip_close_confirmation_for_processes_named](skip_close_confirmation_for_processes_named.md),
the tab asks you to confirm. With this option set to `true`, a double
click on the close button closes the tab without waiting for the answer,
so you don't have to move to the `Yes` button. A single click asks as
before. A double click is two clicks within the double click time of the
system (500 milliseconds on other systems than Windows).

The first click of the double click puts up the prompt and the second one
answers it. A slower click while the prompt is up leaves it up. A double
click closes one tab only: when its first click closes a tab that doesn't
ask, the second click is dropped rather than landing on the next tab,
which slides under the mouse.

The close button acts when the mouse button is let go on it: move the
mouse off it first to change your mind.

Only the close button of the tab counts: closing a tab with the middle
button or with [CloseCurrentTab](../keyassignment/CloseCurrentTab.md),
and closing a pane or a window, ask as before.

Defaults to `false`.

```lua
config.tab_close_button_double_click_closes = true
```
