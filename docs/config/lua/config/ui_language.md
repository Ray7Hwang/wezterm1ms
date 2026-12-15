---
tags:
  - appearance
---
# `ui_language = "en"`

The language of the [sidebar](file_sidebar.md), the menu of a tab and their
messages:

| Value | Language |
|---|---|
| `"en"` | English, the default |
| `"zh-TW"` | Traditional Chinese, 繁體中文 |
| `"zh-CN"` | Simplified Chinese, 简体中文 |

```lua
config.ui_language = 'zh-TW'
```

With the configuration built into the program, the language is chosen in
the settings, under Appearance, and this option follows it. The commands
that a new commands view starts with are in this language too.

The rest of wezterm, such as the command palette and the launcher, is in
English.
