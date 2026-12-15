---
tags:
  - appearance
---
# `ui_colors`

The colors of what is drawn around the terminal: the
[sidebar](file_sidebar.md), the menu of a tab and the cards of
[content_card_gap](content_card_gap.md). Those not given are mixed from the
colors of the tab bar.

```lua
config.ui_colors = {
  -- Behind the cards; use the same as the background of the tab bar
  chrome = '#0d1210',
  -- The panel of the sidebar
  surface = '#151a18',
  -- Under the mouse, boxes to type into, the commands of the AI
  raised = '#1e2422',
  -- What is selected
  selected = '#2a312e',
  -- Menus
  popup = '#1e2422',
  -- The outline of the cards, and of boxes and menus
  line = '#232a27',
  line_strong = '#343c39',
  -- Text, what comes second to it, and small print
  text = '#e4e9e6',
  text_secondary = '#a3ada8',
  text_tertiary = '#7f8a85',
  -- What is on and the main button, and the text on it
  accent = '#5fc59b',
  accent_text = '#08130e',
  -- What deletes or can do harm, and errors
  danger = '#e5807a',
}
```
