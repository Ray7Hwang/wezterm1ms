-- 自己的 WezTerm 設定（第一次開啟 WezTerm 時自動產生）
-- 第一行先載入程式內建的設定，下面只寫要改的項目；儲存後 WezTerm 會自動重新載入。
-- 可修改的項目：https://wezterm.org/config/lua/config/index.html
local wezterm = require 'wezterm'
local config = require 'wezterm_default'

-- 終端字級。設定頁（側邊欄最下面的齒輪 → 外觀 → 字級）改的也是這一行
config.font_size = 13

-- 範例：
-- config.scrollback_lines = 50000
-- config.default_cursor_style = 'SteadyBlock'
-- table.insert(config.keys, { key = 'phys:K', mods = 'CTRL|SHIFT', action = wezterm.action.ClearScrollback 'ScrollbackAndViewport' })

-- >>> AI 服務（設定頁自動維護這一段；也可以手改，一家一行，都是 OpenAI 相容介面）
-- ai_service：目前使用哪一家（對應下面的 name）；api_key 只存在這裡，請勿將此檔案傳給他人
local ai_service = 'OpenAI'
local ai_services = {
  { name = 'OpenAI', base_url = 'https://api.openai.com/v1', model = 'gpt-5.6-luna', api_key = '' },
  { name = 'OpenRouter', base_url = 'https://openrouter.ai/api/v1', model = 'anthropic/claude-sonnet-4', api_key = '' },
}
-- <<< AI 服務

return config
