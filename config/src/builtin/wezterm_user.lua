-- 自己的 WezTerm 配置（第一次打开 WezTerm 时自动生成）
-- 第一行先载入程序带的配置，下面只写要改的；保存后 WezTerm 自动重新加载。
-- 能改的项：https://wezterm.org/config/lua/config/index.html
local wezterm = require 'wezterm'
local config = require 'wezterm_default'

-- 终端字号。设置页（侧边栏最下面的齿轮 → 外观 → 字号）改的也是这一行
config.font_size = 13

-- 例：
-- config.scrollback_lines = 50000
-- config.default_cursor_style = 'SteadyBlock'
-- table.insert(config.keys, { key = 'phys:K', mods = 'CTRL|SHIFT', action = wezterm.action.ClearScrollback 'ScrollbackAndViewport' })

return config
