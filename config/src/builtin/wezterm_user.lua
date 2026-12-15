-- Your WezTerm configuration, created the first time WezTerm was opened.
-- It loads the configuration built into the program first, so only what you want to change goes here.
-- WezTerm applies it when the file is saved. All the options: https://wezterm.org/config/lua/config/index.html
local wezterm = require 'wezterm'
local config = require 'wezterm_default'

-- The font size of the terminal; the settings (the gear at the bottom of the sidebar) change this line too
config.font_size = 13

-- For example:
-- config.scrollback_lines = 50000
-- config.default_cursor_style = 'SteadyBlock'
-- table.insert(config.keys, { key = 'phys:K', mods = 'CTRL|SHIFT', action = wezterm.action.ClearScrollback 'ScrollbackAndViewport' })

-- >>> AI services (kept by the settings page; can be edited by hand, one service per line, all OpenAI-compatible)
-- ai_service: the one in use (a name below). The API keys are only kept here: do not share this file
local ai_service = 'OpenAI'
local ai_services = {
  { name = 'OpenAI', base_url = 'https://api.openai.com/v1', model = 'gpt-5.6-luna', api_key = '' },
  { name = 'OpenRouter', base_url = 'https://openrouter.ai/api/v1', model = 'anthropic/claude-sonnet-4', api_key = '' },
}
-- <<< AI services

return config
