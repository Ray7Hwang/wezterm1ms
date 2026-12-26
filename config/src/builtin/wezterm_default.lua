-- WezTerm 內建配置（出廠配置，261204）
--
-- 沒有 ~/.wezterm.lua（也沒有 ~/.config/wezterm/wezterm.lua、程式旁邊的 wezterm.lua）時，程式用這一份：
-- 第一次裝好開啟就是這個樣子。它是照作者日常在 Windows 上用的配置整理出來的，Windows 和 macOS 共用。
--
-- 想改幾項時，不用把整份抄過去：~/.wezterm.lua 裡寫
--     local wezterm = require 'wezterm'
--     local config = require 'wezterm_default'   -- 就是這一份
--     config.font_size = 13                       -- 在下面改自己要的
--     return config
-- 261214 起第一次開啟時程式自動寫好這樣一個檔案（模板是旁邊的 wezterm_user.lua），之後用的都是它；
-- 只有寫不進去、或者使用者把它刪了，才直接用這一份。
-- 字號只寫在 ~/.wezterm.lua 的 config.font_size 那一行，設定頁改字號也是改那一行（第 0 節）；
-- 外觀、透明這些在設定頁改，存在 ~/.wezterm-theme.json，不用改配置。
--
-- 注意：這份配置也會被 require，最外層（不在事件處理函式里）不能呼叫 wezterm.run_child_process、
-- wezterm.read_dir 這類要等待的函式，require 等不了它們。

local wezterm = require 'wezterm'
local act = wezterm.action
local IS_WIN = wezterm.target_triple:find('windows') ~= nil
local IS_MAC = wezterm.target_triple:find('apple') ~= nil
-- 介面文案裡的 Alt 鍵名：macOS 上叫 Option
local ALT_NAME = IS_MAC and 'Option' or 'Alt'
local config = wezterm.config_builder and wezterm.config_builder() or {}

local function file_exists(path)
  local f = path and io.open(path, 'rb')
  if f then
    f:close()
    return true
  end
  return false
end

-- 建目錄（已有就不動）。要等子程序，只能在事件處理函式里調，不能在最外層調
local function make_dir(path)
  if pcall(wezterm.read_dir, path) then
    return true
  end
  if IS_WIN then
    wezterm.run_child_process { 'cmd.exe', '/c', 'mkdir', (path:gsub('/', '\\')) }
  else
    wezterm.run_child_process { 'mkdir', '-p', path }
  end
  return (pcall(wezterm.read_dir, path))
end

-- 舊版程式沒有的函式（被別的版本 require 時）：當作沒有
local function builtin_fn(name)
  local f = wezterm[name]
  return type(f) == 'function' and f or function() return nil end
end


-- =================================================
-- 0. 設定頁存的偏好（~/.wezterm-theme.json）
-- =================================================
-- { "language": "en", "theme": "pine", "mode": "system", "transparency": 10, "bar_size": 41.3333, "font_en": "bundled", "font_zh": "auto" }
--   language   界面的語言：en（出廠）、zh-TW、zh-CN
--   theme      主題，見第 3 節 THEMES 的 id
--   mode       system 跟隨系統的深色/淺色，dark 一直深色，light 一直淺色
--   transparency 視窗有多透明，百分比，0（完全不透明）到 80，出廠 10（261226）：Windows 透出模糊的桌布，macOS 是系統的毛玻璃。
--              以前是開關 opacity（true/false），關過的人換成 0
--   bar_size   標籤欄多高、右邊側邊欄圖示那一列多寬（兩個一樣），100% 縮放時的畫素，34 到 56，出廠是 150% 縮放時的 62；
--              設定頁按所在螢幕的實際畫素一格一格調，所以存的常帶小數；只有 Windows（261226，見第 3 節 fancy_tab_bar_height）
--   motion     標籤、側邊欄按鈕的高亮和側邊欄面板滑過去，滑鼠附近的邊框亮起來；出廠開（261226）
--   font_en    終端字型（只有 macOS）：bundled 是內建的 Maple Mono NF CN，或系統裡字型的家族名
--   font_zh    終端的中文字型，font_en 沒有中文字形時才用得上：auto（蘋方）、bundled 或家族名
--   auto_install 有新版本時自己下載安裝，等窗格都空閒了重啟換上（Windows 會彈一次管理員確認）；出廠開（261226）。
--              以前叫 auto_update、出廠關，改別的偏好時會連它一起寫進檔案，分不清是不是使用者關的，所以換了名字
--   tab_keys   標籤對應鍵盤 F1–F12：標籤名前加 F1、F2……，Alt+F1… 跳過去，狀態寫給鍵盤讀；出廠關（261218，見第 9 節）
--   scroll_bar 捲軸：滑鼠靠近終端右邊、或自己捲動時才出現的細線，程式輸出的捲屏不算；Claude Code、Codex 這類全屏程式裡也能拖；出廠開（261223）
--   tab_line_color_mode 目前標籤下面那條線（在標籤和終端卡片中間）和捲軸的顏色：theme 跟隨主題（出廠），custom 用 tab_line_color（261219）
--   tab_line_color 自訂的顏色，#RRGGBB 之類；切回跟隨主題時留著，再切回自訂不用重填
--   program_clipboard 允許程式經終端寫剪貼簿（OSC 52）；出廠開，關掉後 SSH 裡的 vim、tmux 複製不到本機，自己劃選、按鍵複製照舊（261223）
-- 檔案不存在或寫錯時用下面的預設值。WEZTERM_THEME_FILE 給測試換檔案，不動真的偏好。
-- 261213 以前字號也存在這裡（font_size），261214 起改寫在配置檔案裡（見下面），這裡的舊值不再讀
local THEME_FILE = os.getenv('WEZTERM_THEME_FILE') or (wezterm.home_dir .. '/.wezterm-theme.json')
local DEFAULT_PREFS = { language = 'en', theme = 'pine', mode = 'system', transparency = 10, bar_size = 62 / 1.5,
  font_en = 'bundled', font_zh = 'auto', auto_install = true, tab_keys = false, scroll_bar = true,
  tab_line_color_mode = 'theme', tab_line_color = '', program_clipboard = true, motion = true }

local function read_prefs()
  local prefs = {}
  for k, v in pairs(DEFAULT_PREFS) do
    prefs[k] = v
  end
  local f = io.open(THEME_FILE, 'r')
  if f then
    local ok, data = pcall(wezterm.json_parse, f:read('*a'))
    f:close()
    if ok and type(data) == 'table' then
      for k, v in pairs(data) do
        if DEFAULT_PREFS[k] ~= nil and type(v) == type(DEFAULT_PREFS[k]) then
          prefs[k] = v
        end
      end
      if data.transparency == nil and data.opacity == false then
        prefs.transparency = 0
      end
    end
  end
  prefs.transparency = math.max(0, math.min(80, prefs.transparency))
  prefs.bar_size = math.max(34, math.min(56, prefs.bar_size))
  -- 261115–261203 的主題 id：termius-dark 現在是 termius 的深色
  if prefs.theme == 'termius-dark' then
    prefs.theme = 'termius'
  end
  if prefs.mode ~= 'dark' and prefs.mode ~= 'light' then
    prefs.mode = 'system'
  end
  if prefs.language ~= 'zh-TW' and prefs.language ~= 'zh-CN' then
    prefs.language = 'en'
  end
  return prefs
end

local PREFS = read_prefs()

-- 界面的文案：英文、繁體、簡體，用哪種看設定頁“外觀”裡的“語言”（261215）。
-- 側邊欄、標籤選單是程式自己畫的，它們的文案在原始碼裡（config/src/i18n.rs 的 t!、tf!），語言用 config.ui_language
local LANG = PREFS.language
local function T(en, tw, cn)
  return LANG == 'zh-TW' and tw or LANG == 'zh-CN' and cn or en
end
pcall(function() config.ui_language = LANG end)

-- 改一項偏好：寫回檔案，重新載入配置，所有視窗一起變
local function save_pref(key, value)
  local prefs = read_prefs()
  prefs[key] = value
  local f = io.open(THEME_FILE, 'w')
  if not f then
    return false, T('Cannot write to ', '寫不進 ', '写不进 ') .. THEME_FILE
  end
  f:write(wezterm.json_encode(prefs))
  f:close()
  LANG = prefs.language   -- 新配置載入好之前，接下來的話已經用新的語言說
  wezterm.reload_configuration()
  return true
end

-- 字號（261214）：出廠一律 13，終端、標籤欄、命令面板都是 13，統一簡單。
-- macOS 按 72 dpi、Windows 按 96 dpi 換算，同樣的 13 在 macOS 上看著小一圈，這是有意不分平臺的。
-- 使用者的字號只寫在配置檔案（第一次開啟時自動生成的 ~/.wezterm.lua）裡頂格的一行 config.font_size = 13：
-- 可以直接改那一行，設定頁改字號也是改那一行。這份配置載入時先把那一行讀出來，
-- 視窗開多大（第 10 節）按它算；配置檔案接著也會把 config.font_size 設成同一個數。
local DEFAULT_FONT_SIZE = 13
local FONT_SIZES = {}   -- 設定頁裡一格一格調，和下面別的 − / ＋ 一樣每格是 1
for n = 8, 32 do
  FONT_SIZES[#FONT_SIZES + 1] = n
end
-- 用的配置檔案。用內建配置時是 ~/.wezterm.lua 本該在的地方，那時還沒有這個檔案
local CONFIG_FILE = wezterm.config_file or (wezterm.home_dir .. '/.wezterm.lua')

local function read_file(path)
  local f = path and io.open(path, 'rb')
  if not f then
    return nil
  end
  local text = f:read('*a')
  f:close()
  return text
end

-- 配置檔案內容裡頂格寫的 config.font_size。返回：那一行寫的數字（只有一行、= 後面是一個數字時才有）、
-- 頂格寫 config.font_size 的行數（= 後面不是單個數字的也算，例如 IS_MAC and 14 or 13）
local function font_size_line(text)
  local size, lines = nil, 0
  for rest in ('\n' .. text):gmatch('\nconfig%.font_size[ \t]*=[ \t]*([^\r\n]*)') do
    lines = lines + 1
    size = tonumber(rest:match('^(%d+%.?%d*)[ \t]*$') or rest:match('^(%d+%.?%d*)[ \t]*%-%-'))
  end
  return lines == 1 and size or nil, lines
end

-- 配置檔案裡現在寫的字號；沒有配置檔案、沒寫或寫法認不出時是 nil
local function file_font_size()
  local text = read_file(CONFIG_FILE)
  return text and (font_size_line(text)) or nil
end

-- 把字號寫進配置檔案：改那一行；沒有配置檔案就照第一次開啟時的模板建一個；
-- 檔案裡沒寫字號，就在最後的 return config 前面加一行。寫好後重新載入，所有視窗一起變
local function save_font_size(size)
  local value = string.format('%g', size)
  local function set_line(text)
    return (('\n' .. text):gsub('\n(config%.font_size[ \t]*=[ \t]*)%d+%.?%d*', function(head)
      return '\n' .. head .. value
    end)):sub(2)
  end
  local path = CONFIG_FILE
  local text = read_file(path)
  local new
  if not text then
    local template = builtin_fn('user_config_template')()
    if not template then
      return false, T('This version can\'t create a configuration file for you', '這個版本的程式不能替你建配置檔案', '这个版本的程序不能替你建配置文件')
    end
    new = set_line(template)
  else
    local current, lines = font_size_line(text)
    if lines > 1 then
      return false, path .. T(' has more than one line with config.font_size, please change it there', ' 裡有不止一行 config.font_size，請直接在檔案裡改', ' 里有不止一行 config.font_size，请直接在文件里改')
    elseif lines == 1 and not current then
      return false, path .. T(': config.font_size isn\'t a plain number, please change it there', ' 裡的 config.font_size 不是一個數字，請直接在檔案裡改', ' 里的 config.font_size 不是一个数字，请直接在文件里改')
    elseif lines == 1 then
      new = set_line(text)
    else
      -- 沒寫字號：加在最後一個頂格的 return config 前面，換行符跟著檔案原來的（\r\n 或 \n）
      local s, at = '\n' .. text, nil
      local from = 1
      while true do
        local i = s:find('\nreturn config', from, true)
        if not i then break end
        at, from = i, i + 1
      end
      if not at then
        return false, path .. T(' has no line “return config”. Add this line yourself: config.font_size = ', ' 裡找不到 return config，請自己加一行 config.font_size = ', ' 里找不到 return config，请自己加一行 config.font_size = ') .. value
      end
      local eol = text:find('\r\n', 1, true) and '\r\n' or '\n'
      -- s 裡第 at 個字元是 return 前面的換行，text 裡 return 從第 at 個字元開始
      new = text:sub(1, at - 1) .. 'config.font_size = ' .. value .. eol .. text:sub(at)
    end
  end
  -- 二進位制方式寫：Windows 上文字方式會把 \n 都寫成 \r\n
  local f = io.open(path, 'wb')
  if not f then
    return false, T('Cannot write to ', '寫不進 ', '写不进 ') .. path
  end
  f:write(new)
  f:close()
  wezterm.reload_configuration()
  return true
end

-- AI 服務（261215）：存在配置檔案（~/.wezterm.lua）裡“AI 服務”那一段，跟字號一樣，使用者自己的設定都在自己的
-- 配置檔案裡，升級程式不丟、換電腦帶著走。可以有好幾家（都是 OpenAI 相容介面），ai_service 是現在用的那家：
--   -- >>> AI services ...
--   local ai_service = 'OpenAI'
--   local ai_services = {
--     { name = 'OpenAI', base_url = 'https://api.openai.com/v1', model = 'gpt-5.6-luna', api_key = 'sk-…' },
--   }
--   -- <<< AI services
-- 這兩個 local 設定本身不用：設定頁（這裡）和程式內建的 AI（aicli.rs）讀這一段的文字。AI 只認這種
-- 一家一行、值用引號括起來的寫法，手改時照這個樣子。設定頁改了哪項就把整段重寫一遍
local AI_BLOCK_NAME = 'AI services'
-- 段的名字，後兩個是 261215 當天的版本寫的，照樣認得，重寫時換成第一個
local AI_BLOCK_NAMES = { AI_BLOCK_NAME, 'AI 服務', 'AI 服务' }

-- 那一段在哪裡：開頭、結尾那一行的開頭和末尾；沒有就是 nil
local function find_ai_block(text)
  for _, name in ipairs(AI_BLOCK_NAMES) do
    local from = text:find('-- >>> ' .. name, 1, true)
    if from then
      local to, last = text:find('-- <<< ' .. name, from, true)
      if to then
        return from, to, last
      end
    end
  end
end

-- 出廠附帶的兩家，沒有 key；第一次開啟設定時寫進設定檔，之後可以改、刪、再加別家
local AI_PRESETS = {
  { name = 'OpenAI', base_url = 'https://api.openai.com/v1', model = 'gpt-5.6-luna', api_key = '' },
  { name = 'OpenRouter', base_url = 'https://openrouter.ai/api/v1', model = 'anthropic/claude-sonnet-4', api_key = '' },
}

local function copy_service(s)
  return { name = s.name or '', base_url = s.base_url or '', model = s.model or '', api_key = s.api_key or '' }
end

-- 配置檔案裡的那一段：返回 (現在用的那家的名字, 各家)；沒有這一段時是 nil
local function read_ai_services()
  local text = read_file(CONFIG_FILE)
  if not text then
    return nil
  end
  local from, to = find_ai_block(text)
  if not from then
    return nil
  end
  local chunk = text:sub(from, to - 1) .. '\nreturn ai_service, ai_services'
  local fn = load(chunk, '=' .. AI_BLOCK_NAME, 't', {})
  local ok, active, list = pcall(fn or error)
  if not ok or type(list) ~= 'table' then
    return nil
  end
  local services = {}
  for _, s in ipairs(list) do
    if type(s) == 'table' and type(s.name) == 'string' and s.name ~= '' then
      table.insert(services, copy_service(s))
    end
  end
  return tostring(active or ''), services
end

local function lua_quote(s)
  return "'" .. tostring(s):gsub('\\', '\\\\'):gsub("'", "\\'"):gsub('\r', '\\r'):gsub('\n', '\\n') .. "'"
end

-- 把那一段寫回配置檔案：有就整段換掉，沒有就加在最後一個 return config 前面；沒有配置檔案就照模板建一個
local function write_ai_services(active, services)
  local path = CONFIG_FILE
  local text = read_file(path)
  if not text then
    text = builtin_fn('user_config_template')()
    if not text then
      return false, T('This version can\'t create a configuration file for you', '這個版本的程式不能替你建配置檔案', '这个版本的程序不能替你建配置文件')
    end
  end
  local eol = text:find('\r\n', 1, true) and '\r\n' or '\n'
  local lines = {
    '-- >>> ' .. AI_BLOCK_NAME .. T(' (kept by the settings page; can be edited by hand, one service per line, all OpenAI-compatible)',
      '（設定頁自動維護這一段；也可以手改，一家一行，都是 OpenAI 相容介面）',
      '（设置页自动维护这一段；也可以手改，一家一行，都是 OpenAI 兼容接口）'),
    T('-- ai_service: the one in use (a name below). The API keys are only kept here: do not share this file',
      '-- ai_service：現在用哪家（下面的 name）；api_key 只存在這裡，別把這個檔案發給別人',
      '-- ai_service：现在用哪家（下面的 name）；api_key 只存在这里，别把这个文件发给别人'),
    'local ai_service = ' .. lua_quote(active),
    'local ai_services = {',
  }
  for _, s in ipairs(services) do
    table.insert(lines, string.format('  { name = %s, base_url = %s, model = %s, api_key = %s },',
      lua_quote(s.name), lua_quote(s.base_url), lua_quote(s.model), lua_quote(s.api_key)))
  end
  table.insert(lines, '}')
  table.insert(lines, '-- <<< ' .. AI_BLOCK_NAME)
  local block = table.concat(lines, eol)
  local new
  local from, _, last = find_ai_block(text)
  if from then
    new = text:sub(1, from - 1) .. block .. text:sub(last + 1)
  else
    local s, at, pos = '\n' .. text, nil, 1
    while true do
      local i = s:find('\nreturn config', pos, true)
      if not i then break end
      at, pos = i, i + 1
    end
    if not at then
      return false, path .. T(' has no line “return config”, so the AI services cannot be saved', ' 裡找不到 return config，沒法寫進 AI 服務', ' 里找不到 return config，没法写进 AI 服务')
    end
    new = text:sub(1, at - 1) .. block .. eol .. eol .. text:sub(at)
  end
  local f = io.open(path, 'wb')
  if not f then
    return false, T('Cannot write to ', '寫不進 ', '写不进 ') .. path
  end
  f:write(new)
  f:close()
  return true
end

-- =================================================
-- 1. 核心設定
-- =================================================
-- 用哪個 shell：
--   Windows：裝了 Git for Windows 就用 Git Bash（登入 shell，PATH 裡有 ls、grep 這些），
--            沒有就用 PowerShell 7，再沒有就用系統自帶的 Windows PowerShell
--   macOS、Linux：系統的登入 shell（macOS 預設 zsh），不用設
local GIT_ROOT, GIT_BASH, PWSH
if IS_WIN then
  local pf = os.getenv('ProgramFiles') or 'C:\\Program Files'
  for _, root in ipairs { pf .. '\\Git', (os.getenv('LOCALAPPDATA') or '') .. '\\Programs\\Git' } do
    if file_exists(root .. '\\bin\\bash.exe') then
      GIT_ROOT, GIT_BASH = root, root .. '\\bin\\bash.exe'
      break
    end
  end
  if file_exists(pf .. '\\PowerShell\\7\\pwsh.exe') then
    PWSH = pf .. '\\PowerShell\\7\\pwsh.exe'
  end
  if GIT_BASH then
    config.default_prog = { GIT_BASH, '-l', '-i' }
  elseif PWSH then
    config.default_prog = { PWSH, '-NoLogo' }
  else
    config.default_prog = { 'powershell.exe', '-NoLogo' }
  end
end

-- 直接執行 bash.exe 繞開了 git-bash.exe 啟動器，要自己補上 Git Bash 的環境：
--   MSYSTEM          Git 2.56 起工具鏈在 ucrt64，以前在 mingw64，按目錄判斷
--   MSYS=enable_pcon 用 ConPTY，Claude Code 這類全屏程式重繪更穩
--   CHERE_INVOKING   登入 shell 留在開啟時的目錄，不跳回 ~
--   PYTHONUTF8 / WSL_UTF8  Python 接管線遇到 ✓ 這類字元不報編碼錯誤，wsl.exe 的輸出不亂碼
if GIT_ROOT then
  config.set_environment_variables = {
    MSYSTEM = file_exists(GIT_ROOT .. '\\ucrt64\\bin\\git.exe') and 'UCRT64' or 'MINGW64',
    MSYS = 'enable_pcon',
    CHERE_INVOKING = '1',
    PYTHONUTF8 = '1',
    WSL_UTF8 = '1',
  }
elseif IS_WIN then
  config.set_environment_variables = { PYTHONUTF8 = '1', WSL_UTF8 = '1' }
end

-- Alt（macOS 的 Option）直接交給 shell：Alt+. 插入上一條命令的最後一個引數、Alt+B/F 按詞移動、
-- Alt+Backspace 刪詞。下面第 6 節繫結了的 Alt 組合不受影響
config.send_composed_key_when_left_alt_is_pressed = false
config.send_composed_key_when_right_alt_is_pressed = false

-- 輸入法：候選框用系統自己的視窗（部分第三方中文輸入法在 WezTerm 自繪組字區裡會漏字）
config.use_ime = true
config.ime_preedit_rendering = 'System'

-- Kitty 鍵盤協議：Claude Code 這類全屏程式能收到更準確的按鍵（Ctrl+方向鍵、功能鍵）
config.enable_kitty_keyboard = true

-- 部分第三方輸入法按 Enter 上屏時，小寫 p~z 會遺失或變成 F1~F11：它偽造按鍵時把字元碼當成虛擬鍵碼，
-- win32-input-mode 又把虛擬鍵碼原樣交給控制檯程式。關掉它，只用解碼好的字元
config.allow_win32_input_mode = false

config.scrollback_lines = 10000
config.audible_bell = 'Disabled'
-- 自動更新：啟動後和每天各查一次 wezterm1ms 自己的發佈頁（不是官方的），有新版就裝好，等空閒重啟
-- （wezterm-gui/src/update.rs）。關掉後只有在設定頁點“檢查更新”才查，查到了一樣一路裝好
config.check_for_updates = PREFS.auto_install
config.warn_about_missing_glyphs = false

-- =================================================
-- 2. 渲染
-- =================================================
-- Windows 用 OpenGL（底下預設走 ANGLE，見 prefer_egl）：第一次開啟比 WebGPU 快（沒有著色器編譯），
-- 記憶體也少得多（MSI 實測 4 窗 9 標籤 312 MB，WebGPU 1155 MB）。
-- macOS 用 WebGPU（Metal）：261211 在 MacBook 上實測，記憶體處處更低（footprint 1 窗 63 對 78 MB、
-- 4 窗 9 標籤 171 對 336 MB，OpenGL 關掉的視窗還留著繪製面），啟動一樣快（0.30 對 0.33 秒），
-- 半透明和背景模糊一樣；代價是刷屏時多用約 4% 的一個核（44% 對 39%）。
config.front_end = IS_MAC and 'WebGpu' or 'OpenGL'
config.max_fps = 120
config.animation_fps = 60
config.cursor_blink_rate = 600
config.cursor_blink_ease_in = 'Constant'
config.cursor_blink_ease_out = 'Constant'

-- =================================================
-- 3. 外觀：主題 × 深色/淺色
-- =================================================
-- 每個主題一對配色，系統是深色時用 dark、淺色時用 light（設定頁可以固定成一邊）。
-- 一套配色十幾個顏色，終端、標籤欄、側邊欄、選單全部由它算出來，所以整個視窗總是一個調子：
--   bg      終端和面板這兩張卡片的底      chrome  卡片外面那一圈，標籤欄也在上面
--   raise   滑鼠移上去、輸入框            sel     選中              pop   選單
--   line    卡片的邊、分隔線              line2   選單的邊
--   fg      文字      fg2  圖示、次要文字      fg3  小字說明
--   acc     強調色，只給主按鈕、目前所在的圖示、輸入框焦點      accfg  強調色上面的字
--   red grn yel blu mag cyn  終端的六種顏色
-- scheme 有寫的，終端的 16 色用 WezTerm 自帶或下面定義的那套，其餘照樣用這裡的。
-- 文字和底色的對比度都在 4.5 以上。出廠預設是松煙（261215 選的，設計稿在 261215界面重設計\設計稿\）。
local THEMES = {
  {
    id = 'pine', name = { 'Pine', '松煙', '松烟' },
    dark = {
      bg = '#131817', chrome = '#0b0f0e', raise = '#1c2321', sel = '#27302d', pop = '#1a201e',
      line = '#212927', line2 = '#303a37', fg = '#dfe6e2', fg2 = '#9ca9a3', fg3 = '#7f8d87',
      acc = '#63c49d', accfg = '#0d1412',
      red = '#e2887e', grn = '#7fc79f', yel = '#d4b574', blu = '#86b3d6', mag = '#bd9fd0', cyn = '#79c2bd',
    },
    light = {
      bg = '#fcfdfc', chrome = '#eef2f0', raise = '#eef2f0', sel = '#dee5e1', pop = '#fcfdfc',
      line = '#e2e8e5', line2 = '#d0d8d4', fg = '#141a17', fg2 = '#4d5c55', fg3 = '#687670',
      acc = '#14855c', accfg = '#ffffff',
      red = '#dc2f2f', grn = '#149448', yel = '#cf7200', blu = '#1d63dc', mag = '#a82ca8', cyn = '#008e99',
    },
  },
  {
    id = 'graphite', name = { 'Graphite', '石墨', '石墨' },
    dark = {
      bg = '#17181a', chrome = '#0f1011', raise = '#212225', sel = '#2d2e32', pop = '#1e1f22',
      line = '#26272a', line2 = '#34353a', fg = '#e3e4e6', fg2 = '#a2a4aa', fg3 = '#888a91',
      acc = '#e3e4e6', accfg = '#17181a',
      red = '#e5857f', grn = '#93c193', yel = '#d8b372', blu = '#8bb1e0', mag = '#c49bd8', cyn = '#82bfc1',
    },
    light = {
      bg = '#fdfdfe', chrome = '#f1f1f3', raise = '#f1f1f3', sel = '#e3e3e6', pop = '#fdfdfe',
      line = '#e7e7ea', line2 = '#d6d7db', fg = '#16171a', fg2 = '#52555c', fg3 = '#6e717a',
      acc = '#16171a', accfg = '#ffffff',
      red = '#dc2626', grn = '#169442', yel = '#d47200', blu = '#2260e0', mag = '#a62bb0', cyn = '#028da3',
    },
  },
  {
    id = 'neutral', name = { 'Neutral', '系統', '系统' },
    dark = {
      bg = '#1c1c1e', chrome = '#111113', raise = '#29292c', sel = '#363639', pop = '#262629',
      line = '#2c2c2f', line2 = '#3d3d41', fg = '#e8e8ec', fg2 = '#a8a8b0', fg3 = '#909098',
      acc = '#5aa7ff', accfg = '#0b1a2b',
      red = '#ff8178', grn = '#77cf80', yel = '#f0c060', blu = '#70b1ff', mag = '#d79cf5', cyn = '#72cbe0',
    },
    light = {
      bg = '#fdfdfe', chrome = '#ebebee', raise = '#f1f1f4', sel = '#e2e2e7', pop = '#fdfdfe',
      line = '#e5e5e9', line2 = '#d3d3d9', fg = '#141417', fg2 = '#505058', fg3 = '#6c6c75',
      acc = '#0a63d1', accfg = '#ffffff',
      red = '#e02424', grn = '#15963c', yel = '#d97100', blu = '#1464e6', mag = '#a82cb8', cyn = '#008da8',
    },
  },
  {
    id = 'ink', name = { 'Indigo', '靛夜', '靛夜' },
    dark = {
      bg = '#151722', chrome = '#0f1019', raise = '#1f2230', sel = '#2a2e40', pop = '#1c1f2c',
      line = '#242838', line2 = '#343950', fg = '#dfe2ef', fg2 = '#9da3ba', fg3 = '#848aa3',
      acc = '#97a8ff', accfg = '#12141f',
      red = '#ec8a92', grn = '#8dc9a1', yel = '#dcb97c', blu = '#8fb0f5', mag = '#c3a0ec', cyn = '#80c4d6',
    },
    light = {
      bg = '#fcfcfe', chrome = '#eeeff6', raise = '#eff0f7', sel = '#dfe1ee', pop = '#fcfcfe',
      line = '#e4e5ef', line2 = '#d1d3e2', fg = '#161926', fg2 = '#4e5369', fg3 = '#6b7088',
      acc = '#3b4fd4', accfg = '#ffffff',
      red = '#df2642', grn = '#14944e', yel = '#d47200', blu = '#255ee8', mag = '#b02aa8', cyn = '#008fa6',
    },
  },
  {
    id = 'termius', name = 'Termius',
    dark = {
      scheme = 'Termius Dark',
      bg = '#141729', chrome = '#0f1120', raise = '#222538', sel = '#2a2e44', pop = '#1d2034',
      line = '#23273c', line2 = '#343851', fg = '#e2e3e8', fg2 = '#9ea2b5', fg3 = '#8d91a5',
      acc = '#21b568', accfg = '#0b1a14',
      red = '#ff7375', grn = '#21b568', yel = '#eca855', blu = '#44a7ff',
    },
    light = {
      scheme = 'Termius Light',
      bg = '#f8f9fc', chrome = '#eceef4', raise = '#eaecf2', sel = '#d8dce6', pop = '#ffffff',
      line = '#e1e4ec', line2 = '#cfd3de', fg = '#151d2b', fg2 = '#545b6d', fg3 = '#6c7387',
      acc = '#10884f', accfg = '#ffffff',
      red = '#dc2f36', grn = '#129152', yel = '#cc7000', blu = '#1366d6',
    },
  },
  {
    id = 'tokyo-night', name = 'Tokyo Night',
    dark = {
      scheme = 'Tokyo Night',
      bg = '#1a1b26', chrome = '#13141c', raise = '#24283b', sel = '#2f354d', pop = '#1f2335',
      line = '#262a3e', line2 = '#3b4261', fg = '#c0caf5', fg2 = '#a0a8cc', fg3 = '#8a91b4',
      acc = '#7aa2f7', accfg = '#15161e',
      red = '#f7768e', grn = '#9ece6a', yel = '#e0af68', blu = '#7aa2f7',
    },
    light = {
      scheme = 'Tokyo Night Day',
      bg = '#e8e9ee', chrome = '#d5dae6', raise = '#d8dbe5', sel = '#c8ccdc', pop = '#f0f1f5',
      line = '#d0d3df', line2 = '#b7bcd2', fg = '#1d2238', fg2 = '#4b5372', fg3 = '#626a8a',
      acc = '#2560d8', accfg = '#ffffff',
      red = '#d42054', grn = '#288234', yel = '#b86800', blu = '#2560d8',
    },
  },
  {
    id = 'github', name = 'GitHub',
    dark = {
      scheme = 'GitHub Dark',
      bg = '#0d1117', chrome = '#010409', raise = '#161b22', sel = '#21262d', pop = '#161b22',
      line = '#21262d', line2 = '#30363d', fg = '#e6edf3', fg2 = '#9da7b3', fg3 = '#848d97',
      acc = '#4493f8', accfg = '#010409',
      red = '#ff7b72', grn = '#3fb950', yel = '#d29922', blu = '#58a6ff',
    },
    light = {
      scheme = 'GitHub Light',
      bg = '#fdfdfe', chrome = '#f1f4f7', raise = '#f3f5f8', sel = '#e4e8ed', pop = '#fdfdfe',
      line = '#e1e5ea', line2 = '#d0d7de', fg = '#181c20', fg2 = '#57606a', fg3 = '#6e7781',
      acc = '#0969da', accfg = '#ffffff',
      red = '#da2632', grn = '#188f3d', yel = '#cc6e00', blu = '#0969da',
    },
  },
  {
    id = 'catppuccin', name = 'Catppuccin',
    dark = {
      scheme = 'Catppuccin Mocha',
      bg = '#1e1e2e', chrome = '#14141f', raise = '#28293c', sel = '#363749', pop = '#242437',
      line = '#2b2c3f', line2 = '#45475a', fg = '#cdd6f4', fg2 = '#a6adc8', fg3 = '#9399b2',
      acc = '#cba6f7', accfg = '#1e1e2e',
      red = '#f38ba8', grn = '#a6e3a1', yel = '#f9e2af', blu = '#89b4fa',
    },
    light = {
      scheme = 'Catppuccin Latte',
      bg = '#f2f4f8', chrome = '#e4e7ee', raise = '#e5e8f0', sel = '#d5d9e3', pop = '#f9fafc',
      line = '#dfe2e9', line2 = '#ccd0da', fg = '#2b2e42', fg2 = '#565a74', fg3 = '#6c708a',
      acc = '#8839ef', accfg = '#ffffff',
      red = '#d61842', grn = '#248c20', yel = '#c46b00', blu = '#1e62eb',
    },
  },
}

local function theme_name(t)
  return type(t.name) == 'table' and T(table.unpack(t.name)) or t.name
end

-- WezTerm 沒帶的終端配色。16 色順序：黑 紅 綠 黃 藍 品紅 青 白，然後是亮色版
config.color_schemes = {
  -- 從 Termius 安裝包（resources\app.asar 的 colorSchemesArray）原樣抄來
  ['Termius Dark'] = {
    foreground = '#21b568', background = '#141729',
    cursor_bg = '#21b568', cursor_fg = '#141729', cursor_border = '#21b568',
    selection_bg = 'rgba(33, 181, 104, 0.5)', selection_fg = 'none',
    ansi = { '#343851', '#f24e50', '#008463', '#eca855', '#08639f', '#c13282', '#2091f6', '#e2e3e8' },
    brights = { '#8d91a5', '#ff7375', '#3ed7be', '#fdc47d', '#6ba0c3', '#ff7dc5', '#44a7ff', '#ffffff' },
    split = '#343851', scrollbar_thumb = '#343851', compose_cursor = '#eca855',
    -- 261204：Claude Code 底部的輸入框、選擇題（含自己輸入的答案）裡沒指定顏色的字用白色，
    -- 上面的對話記錄照舊是 Termius 綠。區域由程式認（螢幕底部倒數第二條整行 ─ 以下）
    claude_code_input_fg = '#ffffff',
  },
  -- Termius 的淺色版，照深色版的色相配的（白底、深字，綠色當強調）
  ['Termius Light'] = {
    foreground = '#151d2b', background = '#f8f9fc',
    cursor_bg = '#10884f', cursor_fg = '#ffffff', cursor_border = '#10884f',
    selection_bg = 'rgba(16, 136, 79, 0.22)', selection_fg = 'none',
    ansi = { '#151d2b', '#dc2f36', '#129152', '#cc7000', '#1366d6', '#b82c80', '#008ea8', '#cfd5df' },
    brights = { '#767d90', '#be1c24', '#08753e', '#ab5b00', '#064eb5', '#991b67', '#00738a', '#e6eaf0' },
    split = '#d9dce6', scrollbar_thumb = '#c3c7d4', compose_cursor = '#cc7000',
  },
  -- 覆寫 WezTerm 內建的 Tokyo Night Day：原版正文是藍色、ansi[0] 幾乎和底色一樣白、亮色與普通色完全相同
  ['Tokyo Night Day'] = {
    foreground = '#1d2238', background = '#e8e9ee',
    cursor_bg = '#2560d8', cursor_fg = '#ffffff', cursor_border = '#2560d8',
    selection_bg = 'rgba(37, 96, 216, 0.22)', selection_fg = 'none',
    ansi = { '#1d2238', '#d42054', '#288234', '#b86800', '#2560d8', '#9038d6', '#007f99', '#c4c8d8' },
    brights = { '#6a7290', '#b31240', '#1a6925', '#965200', '#1649b8', '#7522ba', '#00667d', '#dadde8' },
    split = '#d0d3df', scrollbar_thumb = '#b7bcd2', compose_cursor = '#b86800',
  },
  ['GitHub Light'] = {
    foreground = '#181c20', background = '#fdfdfe',
    cursor_bg = '#0969da', cursor_fg = '#ffffff', cursor_border = '#0969da',
    selection_bg = 'rgba(9, 105, 218, 0.2)', selection_fg = 'none',
    ansi = { '#181c20', '#da2632', '#188f3d', '#cc6e00', '#0969da', '#8a4be6', '#088a96', '#d0d5dd' },
    brights = { '#78808a', '#b81422', '#0e732d', '#a85800', '#0550ae', '#6f32cc', '#006f7a', '#e7eaef' },
    split = '#d0d7de', scrollbar_thumb = '#d0d7de', compose_cursor = '#cc6e00',
  },
  -- 覆寫 WezTerm 內建的 Catppuccin Latte：原版 ansi[0]/黃/粉對比度不足 2.4，亮色與普通色完全相同
  ['Catppuccin Latte'] = {
    foreground = '#2b2e42', background = '#f2f4f8',
    cursor_bg = '#8839ef', cursor_fg = '#ffffff', cursor_border = '#8839ef',
    selection_bg = 'rgba(136, 57, 239, 0.18)', selection_fg = 'none',
    ansi = { '#2b2e42', '#d61842', '#248c20', '#c46b00', '#1e62eb', '#bd289c', '#008a94', '#cdd1de' },
    brights = { '#727690', '#b50d32', '#177014', '#a35500', '#1049c4', '#9e1980', '#006e78', '#e3e6ef' },
    split = '#dfe2e9', scrollbar_thumb = '#ccd0da', compose_cursor = '#c46b00',
  },
}

-- 系統現在是不是深色。改了 ~/.wezterm.lua 由後臺執行緒重新載入時，自編譯版給的是介面執行緒上次看到的。
-- 注意：配置載入時不能調 wezterm.gui.screens()，macOS 上它要讀配置，正在載入配置時會卡死（261204 實測）
local function system_is_dark()
  local gui = wezterm.gui
  if gui and gui.get_appearance then
    local ok, appearance = pcall(gui.get_appearance)
    if ok and type(appearance) == 'string' then
      return appearance:find('Dark') ~= nil
    end
  end
  return true
end

local THEME = THEMES[1]
for _, t in ipairs(THEMES) do
  if t.id == PREFS.theme then
    THEME = t
  end
end
local IS_DARK = PREFS.mode == 'dark' or (PREFS.mode == 'system' and system_is_dark())
local UI = IS_DARK and THEME.dark or THEME.light

-- 兩個 #rrggbb 之間的顏色，t 是第二個佔多少
local function mix(a, b, t)
  local out = '#'
  for i = 2, 6, 2 do
    local x, y = tonumber(a:sub(i, i + 1), 16), tonumber(b:sub(i, i + 1), 16)
    out = out .. string.format('%02x', math.floor(x + (y - x) * t + 0.5))
  end
  return out
end

-- 沒寫 scheme 的主題：終端的 16 色由它那套配色算出來
if not UI.scheme then
  UI.scheme = THEME.name[1] .. (IS_DARK and ' Dark' or ' Light')
  -- 亮色版：深色主題往白色提亮；淺色主題在 HSL 空間提高飽和度並加深，保留鮮明色相且與普通色明顯區分
  local function bright(c)
    if IS_DARK then
      return mix(c, '#ffffff', 0.22)
    end
    local r = tonumber(c:sub(2, 3), 16) / 255
    local g = tonumber(c:sub(4, 5), 16) / 255
    local b = tonumber(c:sub(6, 7), 16) / 255
    local mx, mn = math.max(r, g, b), math.min(r, g, b)
    local l = (mx + mn) / 2
    local h, s = 0, 0
    if mx ~= mn then
      local d = mx - mn
      s = l > 0.5 and d / (2 - mx - mn) or d / (mx + mn)
      if mx == r then
        h = (g - b) / d + (g < b and 6 or 0)
      elseif mx == g then
        h = (b - r) / d + 2
      else
        h = (r - g) / d + 4
      end
      h = h / 6
    end
    s = math.min(1, s * 1.15 + 0.06)
    l = l * 0.84
    local function hue2rgb(p, q, t)
      if t < 0 then t = t + 1 end
      if t > 1 then t = t - 1 end
      if t < 1 / 6 then return p + (q - p) * 6 * t end
      if t < 1 / 2 then return q end
      if t < 2 / 3 then return p + (q - p) * (2 / 3 - t) * 6 end
      return p
    end
    local q = l < 0.5 and l * (1 + s) or l + s - l * s
    local p = 2 * l - q
    return string.format(
      '#%02x%02x%02x',
      math.floor(hue2rgb(p, q, h + 1 / 3) * 255 + 0.5),
      math.floor(hue2rgb(p, q, h) * 255 + 0.5),
      math.floor(hue2rgb(p, q, h - 1 / 3) * 255 + 0.5)
    )
  end
  config.color_schemes[UI.scheme] = {
    foreground = UI.fg, background = UI.bg,
    cursor_bg = IS_DARK and UI.fg or UI.acc,
    cursor_fg = IS_DARK and UI.bg or UI.accfg,
    cursor_border = IS_DARK and UI.fg or UI.acc,
    selection_bg = mix(UI.bg, UI.acc, IS_DARK and 0.30 or 0.20), selection_fg = 'none',
    ansi = { IS_DARK and UI.line2 or UI.fg, UI.red, UI.grn, UI.yel, UI.blu, UI.mag, UI.cyn,
             IS_DARK and mix(UI.fg, UI.fg2, 0.3) or UI.line2 },
    brights = { IS_DARK and UI.fg3 or mix(UI.fg, UI.bg, 0.45), bright(UI.red), bright(UI.grn), bright(UI.yel),
                bright(UI.blu), bright(UI.mag), bright(UI.cyn), IS_DARK and '#ffffff' or UI.raise },
    split = UI.line, scrollbar_thumb = UI.line2, compose_cursor = UI.yel,
  }
end
config.color_scheme = UI.scheme

-- 261213：固定用內建的 Maple Mono NF CN v7.9，不讓系統裡同名的舊版替代。
-- 和字型有關的都放在 fonts 裡：Lua 一個檔案最多 200 個區域性變數，這個檔案已經快滿了
local fonts = {}
-- 官網試字臺（https://font.subf.dev/zh-cn/playground/）選出的正文特性，261223 重選：
-- cv33–cv36 只管斜體；標籤欄另外設定，繼續關閉連字。
fonts.maple = { family = 'Maple Mono NF CN (WezTerm bundled)', harfbuzz_features = {
  'calt=1', 'cv01=1', 'cv33=1', 'cv34=1', 'cv35=1', 'cv36=1', 'cv66=1',
  'ss03=1', 'ss07=1', 'ss08=1', 'ss09=1', 'ss10=1', 'ss11=1',
  'zero=0', 'cv02=0', 'cv03=0', 'cv04=0', 'cv05=0', 'cv06=0', 'cv07=0', 'cv08=0',
  'cv09=0', 'cv10=0', 'cv11=0', 'cv31=0', 'cv32=0', 'cv37=0',
  'cv38=0', 'cv39=0', 'cv40=0', 'cv41=0', 'cv42=0', 'cv43=0', 'cv44=0',
  'cv61=0', 'cv62=0', 'cv63=0', 'cv64=0', 'cv65=0', 'cv99=0',
  -- 全形的引號、省略號、破折號：終端裡這幾個字只佔一格，全形的字形會畫到後面的字上，不要開
  'cv96=0', 'cv97=0', 'cv98=0',
  'ss01=0', 'ss02=0', 'ss04=0', 'ss05=0', 'ss06=0',
} }
-- 系統的中文字型：界面是簡體時先用簡體的，別的時候先用繁體的，另一種補它沒有的字
local CJK_FONTS = IS_MAC and { 'PingFang TC', 'PingFang SC' } or { 'Microsoft JhengHei UI', 'Microsoft YaHei UI' }
if LANG == 'zh-CN' then
  CJK_FONTS = { CJK_FONTS[2], CJK_FONTS[1] }
end
fonts.jetbrains = { family = 'JetBrains Mono', harfbuzz_features = { 'calt=0', 'clig=0', 'liga=0' } }

-- macOS 上裝的字型（GitHub 的 PR #1，261215）：按名字排好的列表，和按家族名查的表。
-- 列一次要把所有字型看一遍，所以只在用得上時才列：選了系統字型，或在設定頁展開列表
function fonts.list(refresh)
  local list = IS_MAC and builtin_fn('system_fonts')(refresh or false) or {}
  local map = {}
  for _, info in ipairs(list) do
    map[info.family] = info
  end
  return list, map
end

-- 偏好裡選的終端字型；nil 是內建的 Maple（出廠，中英文等寬對齊），選的字型已經不在系統裡時也是
function fonts.chosen(prefs)
  if not IS_MAC or prefs.font_en == 'bundled' then
    return nil
  end
  local _, map = fonts.list(false)
  return map[prefs.font_en]
end

function fonts.terminal()
  local chosen = fonts.chosen(PREFS)
  if not chosen then
    return { fonts.maple, fonts.jetbrains, 'Symbols Nerd Font Mono', CJK_FONTS[1], CJK_FONTS[2] }
  end
  local list = { chosen.family, 'Symbols Nerd Font Mono' }
  if PREFS.font_zh == 'bundled' then
    table.insert(list, fonts.maple)
  elseif PREFS.font_zh ~= 'auto' then
    local _, map = fonts.list(false)
    if map[PREFS.font_zh] then
      table.insert(list, PREFS.font_zh)
    end
  end
  for _, font in ipairs { CJK_FONTS[1], CJK_FONTS[2], fonts.maple, fonts.jetbrains } do
    table.insert(list, font)
  end
  return list
end
function fonts.styled(weight, italic, fg)
  local base = fonts.terminal()
  local out = {}
  for _, item in ipairs(base) do
    local entry = {}
    if type(item) == 'table' then
      for k, v in pairs(item) do
        entry[k] = v
      end
    else
      entry.family = item
    end
    if weight then
      entry.weight = weight
    end
    if italic then
      entry.style = 'Italic'
    end
    table.insert(out, entry)
  end
  local style = wezterm.font_with_fallback(out)
  if fg then
    style.foreground = fg
  end
  return style
end

config.font = wezterm.font_with_fallback(fonts.terminal())
-- 淺色主題優化：
--   1. 保證最低對比度 >= 2.5（在 Oklab 空間保留色相），救回專為深色終端設計的純白/螢光淺黃，
--      同時保留淺色主題原本清爽柔和的次要灰字、分隔線和代碼背景色塊
--   2. 拉開「淡化 / 正文 / 加粗」三層視覺層次：淡化用清爽淺灰 + Light 字重，正文用銳利深墨，
--      加粗用純黑 #000000 + 粗體字形
if not IS_DARK then
  config.text_min_contrast_ratio = 2.5
  local dim_fg = mix(UI.fg, UI.bg, 0.48)
  config.font_rules = {
    { intensity = 'Bold', italic = false, font = fonts.styled('ExtraBold', false, '#000000') },
    { intensity = 'Bold', italic = true, font = fonts.styled('ExtraBold', true, '#000000') },
    { intensity = 'Half', italic = false, font = fonts.styled('Light', false, dim_fg) },
    { intensity = 'Half', italic = true, font = fonts.styled('Light', true, dim_fg) },
  }
end
-- 字號見第 0 節末尾：配置檔案那一行寫的，沒有就是 13；命令面板（Ctrl+Shift+P）、
-- 字元選擇（Ctrl+Shift+U）原來是 14、18，也統一成 13（261214）
config.font_size = file_font_size() or DEFAULT_FONT_SIZE
config.command_palette_font_size = DEFAULT_FONT_SIZE
config.char_select_font_size = DEFAULT_FONT_SIZE
config.default_cursor_style = 'BlinkingBar'

-- 標籤欄和視窗按鈕合在一起，沒有單獨的標題欄：Windows 的最小化/最大化/關閉在右上角，
-- macOS 的紅綠燈在左上角，都畫在標籤欄裡
config.window_decorations = 'INTEGRATED_BUTTONS|RESIZE'

-- 半透明：不讓後面的視窗直接透出來，那樣很亂。
-- Windows 透出模糊的桌布，由程式自己讀桌布、自己模糊（261226）：以前用系統的雲母（Mica），
-- 系統設定裡“透明效果”關著時它只給一種純色，等於沒有。標籤欄和四周透得多，兩張卡片透得少，字照樣清楚；
-- 桌布太亮（深色主題）或太暗（淺色主題）時程式會壓一壓，所以不用管系統是深色還是淺色，Windows 10 也能用
local CAN_BLUR = IS_MAC or IS_WIN
config.window_background_opacity = 1.0
local SEE_THROUGH = PREFS.transparency / 100
if SEE_THROUGH > 0 and IS_WIN then
  config.window_glass = SEE_THROUGH
  config.window_background_opacity = 1 - SEE_THROUGH * (IS_DARK and 0.4 or 0.3)
elseif SEE_THROUGH > 0 and IS_MAC and IS_DARK == system_is_dark() then
  -- macOS 用系統的毛玻璃。透出來的底子跟著系統的深淺色：界面固定成另一邊時（系統深色、界面淺色），
  -- 白底會發灰、黑底會發白，兩張卡片也分不清，這時不透明（261215）
  config.window_background_opacity = 1 - SEE_THROUGH * (IS_DARK and 0.5 or 0.3)
  config.macos_window_background_blur = 40
end
-- 高亮滑過去、側邊欄滑出來、滑鼠附近的邊框亮起來（261226）；終端裡的內容從不等動畫
config.ui_motion = PREFS.motion
config.pointer_light = PREFS.motion

config.window_close_confirmation = 'NeverPrompt'
config.skip_close_confirmation_for_processes_named = {
  'bash', 'bash.exe', 'sh', 'sh.exe', 'zsh', 'zsh.exe', 'fish', 'tmux', 'nu',
  'cmd.exe', 'pwsh.exe', 'powershell.exe', 'wsl.exe', 'wslhost.exe',
  'claude', 'claude.exe', 'node', 'node.exe',
}

-- 下面幾項是自編譯版加的配置，官方版不認識，用 pcall 跳過
-- 雙擊標籤上的 × 直接關，單擊照舊問一下
pcall(function() config.tab_close_button_double_click_closes = true end)
pcall(function() config.tab_close_button_second_click_ms = 1000 end)
-- 標籤平時一樣寬，標籤多了再一起變窄（界面字型的字寬有大有小，這裡按平均寬度算）
pcall(function() config.tab_min_width = 12 end)
-- 標籤前面的圖示占固定寬度（2 個字寬），轉圈、換圖示時標籤不跟著變寬變窄。
-- 打開“標籤對應 F 鍵”時 F1、F2 畫成圖示前面的小鍵帽（自編譯版的標籤欄自己畫，261218），圖示照樣定寬；
-- ! ? ✕ 不在槽裡，照舊跟在圖示後面
pcall(function() config.tab_icon_width = 2 end)
-- 目前標籤下面那條線（壓在終端卡片頂邊上，和標籤一樣寬）和捲軸的顏色：出廠跟隨主題的強調色，
-- 設定頁選“自訂”並填了能認的顏色才換（261219）；手改檔案寫錯了也不讓整份配置載入失敗
if PREFS.tab_line_color_mode == 'custom' and PREFS.tab_line_color ~= ''
    and pcall(wezterm.color.parse, PREFS.tab_line_color) then
  pcall(function() config.active_tab_line_color = PREFS.tab_line_color end)
end
-- 程式（AI、vim、tmux，包括 SSH 對面的）用 OSC 52 寫剪貼簿：設定頁可以關（261223）。
-- 只在關掉時寫，配置檔案裡自己寫的那一行照樣有效
if not PREFS.program_clipboard then
  pcall(function() config.allow_program_clipboard_writes = false end)
end
-- 終端和側邊欄的面板是兩張圓角卡片，浮在深一級的底上，標籤和圖示留在底上（261215）。
-- 間距、圓角按 96 dpi 的畫素寫，螢幕縮放時跟著放大；間距設成 0 就回到以前鋪滿的樣子
pcall(function()
  config.content_card_gap = 8
  config.content_card_radius = 10
  config.ui_colors = {
    chrome = UI.chrome, surface = UI.bg, raised = UI.raise, selected = UI.sel, popup = UI.pop,
    line = UI.line, line_strong = UI.line2,
    text = UI.fg, text_secondary = UI.fg2, text_tertiary = UI.fg3,
    accent = UI.acc, accent_text = UI.accfg, danger = UI.red,
  }
  -- 標籤欄和標籤多高，是界面字高的多少倍
  -- 261226 起在設定頁調（偏好 bar_size）：右邊側邊欄圖示那一列跟著變成一樣寬，和標籤欄連成一條邊；字和圖示不變。
  -- 界面字型 Segoe UI 12 一行正好是 64/3 畫素（100% 縮放），除一下就是幾行；標籤上下一共留 12 畫素，給標籤下面那條線。
  -- macOS 不能調：紅綠燈的位置是系統定的，標籤欄矮了它就壓到終端卡片上
  local bar_lines = PREFS.bar_size * 3 / 64
  config.fancy_tab_bar_height = IS_MAC and 2.15 or bar_lines
  config.fancy_tab_height = IS_MAC and 1.6 or math.max(1.1, bar_lines - 0.5625)
  config.file_sidebar_strip_matches_tab_bar = not IS_MAC
  config.file_sidebar_width = 312
  config.file_sidebar_font_size = 11
  config.file_sidebar_small_scale = 0.91
end)
-- 內邊距按字的大小算，換螢幕、改字號時比例不變
config.window_padding = { left = '1.8cell', right = '1.8cell', top = '0.6cell', bottom = '0.4cell' }

-- 不在前臺的窗格暗一點，正在用的那個更顯眼；淺色主題暗得少一點
config.inactive_pane_hsb = IS_DARK and { saturation = 0.75, brightness = 0.65 }
  or { saturation = 0.85, brightness = 0.93 }

-- Fancy 標籤欄必須開著：視窗按鈕、+、側邊欄開關都畫在它上面
config.use_fancy_tab_bar = true
-- 捲軸是疊在右邊空白上的一根細線，滑鼠靠近或自己捲動時才出現，不佔地方（261223）
config.enable_scroll_bar = PREFS.scroll_bar
config.min_scroll_bar_height = '22.5pt'   -- 滑塊最短 30 畫素（96 dpi）

-- =================================================
-- 5. 啟動器（Alt+M / Option+M）：本機裝了的 shell，加上 WSL、SSH 這些自動列出的
-- =================================================
config.launch_menu = {}
if IS_WIN then
  if GIT_BASH then
    table.insert(config.launch_menu, { label = 'Git Bash', args = { GIT_BASH, '-l', '-i' } })
  end
  if PWSH then
    table.insert(config.launch_menu, { label = 'PowerShell 7', args = { PWSH, '-NoLogo' } })
  end
  table.insert(config.launch_menu, { label = 'Windows PowerShell', args = { 'powershell.exe', '-NoLogo' } })
  table.insert(config.launch_menu, { label = T('Command Prompt', '命令提示符', '命令提示符'), args = { 'cmd.exe' } })
end

-- =================================================
-- 5.5 命令面板 (Snippets + AI)：類似 Termius 的常用命令欄，統一入口 Alt + S
-- =================================================
-- Alt + S 彈出輸入框：
--   直接 Enter        → 按分組瀏覽（含“全部命令”“AI 分析常用命令”）
--   關鍵詞 + Enter    → 搜本地命令庫；有命中先列出（第一項可轉問 AI），沒命中自動問 AI
--   ? 或 ？ 開頭      → 跳過本地搜尋，直接問 AI
-- 命令庫：側邊欄資料目錄的 snippets.json（側邊欄“命令”欄增刪改的就是它；還沒改過時用程式帶的入門命令）
--         + ~/.wezterm-ai/snippets_ai.lua（AI 分析生成，AI· 開頭）
-- AI 後端：程式內建（OpenAI 相容介面，wezterm-gui __ai；261216 以前是要 Python 3 的 snip_ai.py）。
--          提問時附帶當前窗格環境：本機/遠端、系統與 shell、當前目錄、螢幕最近幾十行（已脫敏）、收藏的命令
-- ✎ = 只填到命令列，自己按 Enter；▶ = 選中後直接執行（run = true）；⚠ = AI 判斷為危險操作
-- AI 給出的命令一律只填入，不自動執行；只顯示和當前窗格環境匹配的分組（命令庫裡的 env 欄位）
local SNIPPETS_FILE = wezterm.home_dir .. '/.wezterm_snippets.lua'
-- 命令庫和主機存在側邊欄自己的資料目錄裡（snippets.json、hosts.json、keys/），預設 ~/.wezterm-sidebar；
-- 側邊欄“命令”“主機”兩欄增刪改都寫這裡，Alt+S 也讀這裡的 snippets.json。測試時用 WEZTERM_SIDEBAR_DATA 換目錄
local SIDEBAR_DATA = (os.getenv('WEZTERM_SIDEBAR_DATA') or (wezterm.home_dir .. '/.wezterm-sidebar')):gsub('\\', '/')
pcall(function() config.file_sidebar_data_dir = SIDEBAR_DATA end)
-- Windows 自帶的 ssh 要求私鑰檔案只有本人能讀，放在別的盤上常常不滿足；裝了 Git 就用 Git 帶的 ssh，它不查
if GIT_ROOT then
  pcall(function() config.file_sidebar_ssh_program = (GIT_ROOT:gsub('\\', '/')) .. '/usr/bin/ssh.exe' end)
end

-- snippets.json 轉成命令面板用的分組表；沒有這個檔案返回 nil，出錯返回 nil 和原因
local function load_snippets_json()
  local f = io.open(SIDEBAR_DATA .. '/snippets.json', 'r')
  if not f and not file_exists(SNIPPETS_FILE) then
    -- 還沒在側邊欄改過命令：用程式帶的入門命令（側邊欄“命令”欄這時顯示的也是它們）
    local ok, path = pcall(wezterm.builtin_file or error, 'snippets.' .. LANG .. '.json')
    f = ok and path and io.open(path, 'r') or nil
  end
  if not f then
    return nil
  end
  local text = f:read('*a')
  f:close()
  local ok, data = pcall(wezterm.json_parse, text)
  if not (ok and type(data) == 'table') then
    return nil, T('snippets.json is not valid: ', 'snippets.json 格式不對：', 'snippets.json 格式不对：') .. tostring(data)
  end
  local groups, by_name = {}, {}
  for _, g in ipairs(data.groups or {}) do
    local env = g.env and #g.env > 0 and g.env or nil
    by_name[g.name] = { group = g.name, env = env, items = {} }
    table.insert(groups, by_name[g.name])
  end
  for _, it in ipairs(data.snippets or {}) do
    local g = by_name[it.group]
    if not g then
      g = { group = it.group, items = {} }
      by_name[it.group] = g
      table.insert(groups, g)
    end
    table.insert(g.items, { name = it.name, cmd = it.cmd, run = it.run or nil })
  end
  local out = {}
  for _, g in ipairs(groups) do
    if #g.items > 0 then
      table.insert(out, g)
    end
  end
  return out
end
local AI_DIR = wezterm.home_dir .. '/.wezterm-ai'
local AI_SNIPPETS_FILE = AI_DIR .. '/snippets_ai.lua'

-- 執行程式內建 AI 的命令列（wezterm-gui __ai，261216 起，不用 Python），後面接子命令和引數；
-- 用不了時返回 nil 和給使用者看的說明
local function ai_command(...)
  local base = builtin_fn('ai_command')()
  if not base then
    return nil, T('This WezTerm has no built-in AI, restart it to use the new version', '這個 WezTerm 還沒有內建 AI，重啟換上新版再用', '这个 WezTerm 还没有内置 AI，重启换上新版再用')
  end
  make_dir(AI_DIR)
  local cmd = { table.unpack(base) }
  for _, a in ipairs { ... } do
    table.insert(cmd, a)
  end
  return cmd
end

-- AI 說還沒設好（沒有 API Key、模型或介面地址）：開啟側邊欄的設定，那裡能填
-- （AI 給的 code；以前使用者自己放的舊版指令碼沒有 code，看它說的話）
local function is_missing_key(res)
  local text = tostring(res.error or '')
  return res.code == 'setup' or (text:find('還沒有', 1, true) ~= nil and text:find('API Key', 1, true) ~= nil)
end

local function show_ai_setup(window, text)
  window:toast_notification('WezTerm AI', text, nil, 10000)
  pcall(function() window:show_sidebar('settings', false) end)
end

-- 手寫命令庫在前，AI 分析生成的分組追加在後；AI 檔案不存在或出錯時忽略
local function load_snippets(window)
  local ok, data = true, nil
  local json, err = load_snippets_json()
  if json then
    data = json
  elseif err then
    ok, data = false, err
  else
    ok, data = pcall(dofile, SNIPPETS_FILE)
  end
  if not (ok and type(data) == 'table') then
    window:toast_notification('WezTerm', T('Cannot load the commands: ', '命令庫載入失敗：', '命令库加载失败：') .. tostring(data), nil, 6000)
    return nil
  end
  local ok_ai, ai = pcall(dofile, AI_SNIPPETS_FILE)
  if ok_ai and type(ai) == 'table' then
    for _, g in ipairs(ai) do
      table.insert(data, g)
    end
  end
  return data
end

-- 記錄每次從面板發出的命令，供 AI 分析常用命令（一行一條 JSON）
local function log_usage(env, item, source, query)
  local f = io.open(AI_DIR .. '/usage.jsonl', 'a')
    or (make_dir(AI_DIR) and io.open(AI_DIR .. '/usage.jsonl', 'a'))
  if f then
    f:write(wezterm.json_encode {
      t = os.time(), env = env, src = source, name = item.name, cmd = item.cmd, query = query,
    } .. '\n')
    f:close()
  end
end

-- 按顯示寬度補空格（中文佔 2 列），讓名稱和命令對齊
local function pad(s, width)
  local w = wezterm.column_width(s)
  if w >= width then
    return s .. ' '
  end
  return s .. string.rep(' ', width - w)
end

-- label 只用純文字：InputSelector 模糊搜尋直接匹配 label 原文，帶顏色轉義碼會誤命中
local function snippet_label(item, group)
  local first_line = item.cmd:match('^[^\n]*')
  if first_line ~= item.cmd then
    first_line = first_line .. ' …'
  end
  local mark = item.run and '▶ ' or '✎ '
  local prefix = group and pad('[' .. group .. ']', 16) or ''
  return prefix .. mark .. pad(item.name, 26) .. first_line
end

-- 判斷當前窗格的環境，用來過濾命令庫裡帶 env 的分組
--   linux:   SSH Domain（mux 遠端窗格拿不到程序名）或本地 ssh.exe 連出去的會話
--   gitbash: 本地 bash/sh
--   pwsh:    本地 PowerShell
--   macos:   macOS 本機的 zsh/bash（12-02 起；Windows 上的本機 shell 才是 gitbash）
--   其他本地程式（Claude Code、vim 等 TUI）：WezTerm 預設 shell 就是本機 bash，
--   所以按 gitbash 過濾分組；但第二個返回值為 false，不清空當前行，免得干擾 TUI
local ENV_LABELS = { linux = T('Linux, remote', 'Linux 遠端', 'Linux 远程'), gitbash = T('Git Bash', '本機 bash', '本机 bash'),
  pwsh = 'PowerShell', macos = T('macOS', '本機 macOS', '本机 macOS') }
local LOCAL_ENV = IS_MAC and 'macos' or 'gitbash'
local PROC_ENV = {
  ssh = 'linux',
  bash = LOCAL_ENV, sh = LOCAL_ENV, zsh = LOCAL_ENV,
  pwsh = 'pwsh', powershell = 'pwsh',
}

-- 前臺是 TUI 程式時，AI 要回答“在這個程式裡怎麼做”，而不是 shell 命令。
--   shell_prefix：程式裡執行 shell 命令的字首（Claude Code / Codex / pi 都是 !）
--   snippets = false：命令庫裡的 shell 命令在這個程式裡沒法用（vim、REPL、資料庫客戶端…），只走 AI
--   names 匹配程序名/可執行檔名開頭（Claude Code 自動更新後程序名會變成 claude.exe.old.xxx），
--   argv 匹配命令列片段（node 寫的工具程序名都是 node），title 只用於遠端窗格等拿不到程序的情況
local TUI_APPS = {
  { id = 'claude', label = 'Claude Code', shell_prefix = '!', names = { 'claude' },
    argv = { '@anthropic-ai/claude-code', '@anthropic-ai\\claude-code' }, title = 'claude code' },
  { id = 'codex', label = 'Codex CLI', shell_prefix = '!', names = { 'codex' },
    argv = { '@openai/codex', '@openai\\codex' } },
  { id = 'pi', label = 'pi', shell_prefix = '!', argv = { 'pi-coding-agent' }, title = 'π - ' },
  { id = 'gemini', label = 'Gemini CLI', shell_prefix = '!', argv = { '@google/gemini-cli', '@google\\gemini-cli' } },
  { id = 'opencode', label = 'opencode', shell_prefix = '!', names = { 'opencode' }, argv = { 'opencode' } },
  { id = 'vim', label = 'Vim/Neovim', snippets = false, names = { 'vim', 'nvim', 'gvim', 'vi' } },
  { id = 'python', label = 'Python REPL', snippets = false, names = { 'python', 'python3', 'ipython', 'py' }, repl = true },
  { id = 'node', label = 'Node.js REPL', snippets = false, names = { 'node' }, repl = true },
  { id = 'sql', label = T('Database client', '資料庫客戶端', '数据库客户端'), snippets = false,
    names = { 'mysql', 'mariadb', 'psql', 'sqlite3', 'duckdb', 'redis-cli', 'mongosh' } },
  { id = 'pager', label = 'less/man', snippets = false, names = { 'less', 'more', 'man' } },
  { id = 'monitor', label = T('System monitor', '系統監視器', '系统监视器'), snippets = false, names = { 'htop', 'btop', 'top', 'btm', 'ntop' } },
  { id = 'lazygit', label = 'lazygit', snippets = false, names = { 'lazygit', 'gitui', 'tig' } },
  { id = 'filemgr', label = T('File manager', '檔案管理器', '文件管理器'), snippets = false, names = { 'yazi', 'ranger', 'lf', 'nnn', 'mc' } },
  { id = 'tmux', label = 'tmux', names = { 'tmux', 'zellij' } },
}
local SHELL_PROCS = { bash = true, sh = true, zsh = true, fish = true, nu = true,
                      pwsh = true, powershell = true, cmd = true }
local STOP_PROCS = { ['wezterm-gui'] = true, wezterm = true, ['wezterm-mux-server'] = true,
                     openconsole = true, conhost = true, explorer = true }

local function proc_base(path)
  local base = ((path or ''):match('([^\\/]+)$') or ''):lower():gsub('%.exe.*$', '')
  return base
end

local function match_tui(info)
  local names = { proc_base(info.name), proc_base(info.executable), proc_base((info.argv or {})[1]) }
  local argv = table.concat(info.argv or {}, ' '):lower()
  for _, app in ipairs(TUI_APPS) do
    for _, a in ipairs(app.argv or {}) do
      if argv:find(a:lower(), 1, true) then
        return app
      end
    end
    for _, n in ipairs(app.names or {}) do
      for _, have in ipairs(names) do
        -- REPL 只在不帶指令碼引數時算（python foo.py 是在跑指令碼，不是互動）
        if have == n and not (app.repl and #(info.argv or {}) > 1 and not argv:find(' %-i')) then
          return app
        end
      end
    end
  end
end

local function match_tui_title(title)
  title = (title or ''):lower()
  for _, app in ipairs(TUI_APPS) do
    if app.title and title:find(app.title, 1, true) then
      return app
    end
  end
end

-- Windows 沒有前臺程序組，WezTerm 把“最近啟動的程序”當前臺（mux/src/localpane.rs find_youngest），
-- 所以 Claude Code 跑命令時前臺會是它的子程序 bash.exe。這裡從前臺程序沿 ppid 往上走到 WezTerm，
-- 得到“shell → 程式 → 子程序”整條鏈，再從上往下找第一個不是 shell 的程式。
local function process_chain(pane)
  local ok, fg = pcall(function() return pane:get_foreground_process_info() end)
  if not ok or not fg then
    return {}
  end
  local chain, pid = { fg }, fg.ppid
  local get_info = wezterm.procinfo and wezterm.procinfo.get_info_for_pid
  for _ = 1, 20 do
    local info = get_info and pid and pid > 0 and get_info(pid)
    if not info or STOP_PROCS[proc_base(info.name)] then
      break
    end
    table.insert(chain, 1, info)
    pid = info.ppid
  end
  return chain
end

-- 每個窗格最近一次識別到的 TUI，給 collect_context / send_snippet 用
local pane_tui = {}

-- 返回 env, is_shell（前臺是否確認為 shell，決定能否安全清空當前行）, tui（TUI_APPS 裡的一項或通用描述）
local function pane_env(pane)
  local id = pane:pane_id()
  if pane:get_domain_name() ~= 'local' then
    local tui = match_tui_title(pane:get_title())
    pane_tui[id] = tui
    return 'linux', tui == nil, tui
  end
  local env, tui = LOCAL_ENV, nil
  for _, info in ipairs(process_chain(pane)) do
    local base = proc_base(info.name)
    if SHELL_PROCS[base] then
      env = PROC_ENV[base] or env
    elseif base == 'ssh' then
      -- 本地 ssh 連出去：遠端那頭跑的 TUI 只能從標題看
      tui = match_tui_title(pane:get_title())
      pane_tui[id] = tui
      return 'linux', tui == nil, tui
    else
      tui = match_tui(info) or { id = 'other', label = base, argv = info.argv }
      break
    end
  end
  if not tui then
    -- 拿不到程序資訊時退回舊辦法：只看前臺程序名
    local base = proc_base(pane:get_foreground_process_name())
    if base ~= '' and not PROC_ENV[base] then
      tui = match_tui_title(pane:get_title()) or { id = 'other', label = base }
    end
  end
  pane_tui[id] = tui
  return env, tui == nil, tui
end

local function env_title(env, tui)
  if tui then
    return '  [' .. tui.label .. ' · ' .. ENV_LABELS[env] .. ']'
  end
  return '  [' .. ENV_LABELS[env] .. ']'
end

-- 分組沒寫 env 表示所有環境通用
local function group_matches(g, env)
  if not g.env then
    return true
  end
  for _, e in ipairs(g.env) do
    if e == env then
      return true
    end
  end
  return false
end

-- 填入命令前先清空當前輸入行，避免連續選兩條命令被拼在一起
--   bash/zsh（含遠端）：Ctrl+E 到行尾，再 Ctrl+U 刪到行首
--   PowerShell：PSReadLine 的 Esc = 撤銷整行輸入
local CLEAR_LINE = { linux = '\x05\x15', gitbash = '\x05\x15', pwsh = '\x1b', macos = '\x05\x15' }

-- 用 paste 方式傳送：多行命令不會被逐行提前執行；run = true 時再補一個回車
-- 前臺是 TUI 時：
--   - 以 # 開頭的是 AI 給的快捷鍵說明（只能按鍵完成的操作），不傳送，彈通知提示
--   - 命令庫裡的 shell 命令自動加上程式的 shell 字首（如 Claude Code 的 !）
--   - ! 開頭的先“敲”一個 !（Claude Code 靠按鍵切到 bash 模式，貼上進去的 ! 不會切換），其餘再貼上
--   - 一律不自動回車，由使用者確認
local function send_snippet(pane, item, env, is_shell, window)
  local tui = pane_tui[pane:pane_id()]
  local cmd = item.cmd
  if tui then
    if cmd:match('^#') then
      if window then
        window:toast_notification(tui.label, (cmd:gsub('^#%s*', '')), nil, 8000)
      end
      return
    end
    if item.src ~= 'ai' and tui.shell_prefix and not cmd:match('^[/!]') then
      cmd = tui.shell_prefix .. cmd
    end
    if cmd:sub(1, 1) == '!' then
      pane:send_text('!')
      cmd = cmd:sub(2):gsub('^%s+', '')
    end
    pane:send_paste(cmd)
    return
  end
  if is_shell and CLEAR_LINE[env] then
    pane:send_text(CLEAR_LINE[env])
  end
  pane:send_paste(cmd)
  if item.run then
    pane:send_text('\r')
  end
end

local function pane_cwd(pane)
  local ok, url = pcall(function() return pane:get_current_working_dir() end)
  if not ok or not url then
    return ''
  end
  if type(url) == 'userdata' then
    return url.file_path or tostring(url)
  end
  return tostring(url)
end

-- 本地搜尋：空格分隔的每個關鍵詞都要命中（分組名/名稱/命令，不區分大小寫），名稱命中排前面
local function search_snippets(groups, env, query)
  local terms = {}
  for t in query:lower():gmatch('%S+') do
    table.insert(terms, t)
  end
  local hits = {}
  for _, g in ipairs(groups) do
    if group_matches(g, env) then
      for _, item in ipairs(g.items or {}) do
        local name, cmd = item.name:lower(), item.cmd:lower()
        local group = g.group:lower()
        local score = 0
        for _, t in ipairs(terms) do
          if name:find(t, 1, true) then
            score = score + 3
          elseif cmd:find(t, 1, true) then
            score = score + 2
          elseif group:find(t, 1, true) then
            score = score + 1
          else
            score = nil
            break
          end
        end
        if score then
          table.insert(hits, { score = score, group = g.group, item = item })
        end
      end
    end
  end
  table.sort(hits, function(a, b) return a.score > b.score end)
  return hits
end

-- 發給 AI 的環境資訊（AI 那邊再補充本機系統、工具、目錄內容並脫敏）
local function collect_context(pane, env, groups)
  local domain = pane:get_domain_name()
  local ctx = {
    env = env,
    domain = domain,
    title = pane:get_title(),
    cwd = pane_cwd(pane),
    process = pane:get_foreground_process_name(),
    user_vars = pane:get_user_vars(),
  }
  -- 前臺 TUI：id/名稱 + 程序鏈（shell → 程式 → 子程序）+ 程式命令列（AI 那邊脫敏）
  local tui = pane_tui[pane:pane_id()]
  if tui then
    ctx.tui = { id = tui.id, label = tui.label, shell_prefix = tui.shell_prefix,
                argv = tui.argv and table.concat(tui.argv, ' '):sub(1, 300) or nil }
    if domain == 'local' then
      local names = {}
      for _, info in ipairs(process_chain(pane)) do
        table.insert(names, proc_base(info.name))
      end
      ctx.tui.chain = table.concat(names, ' → ')
    end
  end
  local ok, text = pcall(function() return pane:get_logical_lines_as_text(60) end)
  ctx.screen = ok and text or ''
  local ok_d, domains = pcall(function() return config.ssh_domains end)
  for _, d in ipairs(ok_d and domains or {}) do
    if d.name == domain then
      ctx.ssh = { user = d.username }
    end
  end
  local list = {}
  for _, g in ipairs(groups or {}) do
    if group_matches(g, env) then
      for _, item in ipairs(g.items or {}) do
        table.insert(list, { group = g.group, name = item.name, cmd = item.cmd })
      end
    end
  end
  ctx.snippets = list
  return ctx
end

local open_command_panel, show_snippet_groups

local function show_ai_results(window, pane, env, is_shell, query, commands)
  local choices, lookup = {}, {}
  for i, c in ipairs(commands) do
    local id = tostring(i)
    lookup[id] = { name = c.desc, cmd = c.cmd, src = 'ai' }
    table.insert(choices, {
      id = id,
      label = (c.danger and '⚠ ' or '✎ ') .. c.cmd .. '    # ' .. c.desc,
    })
  end
  table.insert(choices, { id = 'retry', label = T('↻ Change the question', '↻ 修改問題重新問', '↻ 修改问题重新问') })

  window:perform_action(act.InputSelector {
    title = 'AI · ' .. query .. env_title(env, pane_tui[pane:pane_id()]),
    choices = choices,
    description = T('Enter or click: insert, without running it   Esc: close   ⚠ changes or deletes data, check it first', 'Enter/單擊 = 填入命令列（不執行）   Esc = 關閉   ⚠ = 危險操作，執行前務必確認', 'Enter/单击 = 填入命令行（不执行）   Esc = 关闭   ⚠ = 危险操作，执行前务必确认'),
    action = wezterm.action_callback(function(win, p, id)
      if not id then
        return
      end
      if id == 'retry' then
        open_command_panel(win, p, '?' .. query)
      elseif lookup[id] then
        send_snippet(p, lookup[id], env, is_shell, win)
        log_usage(env, lookup[id], 'ai', query)
      end
    end),
  }, pane)
end

local function run_ai(window, pane, env, is_shell, query, groups)
  window:set_right_status(wezterm.format {
    { Foreground = { AnsiColor = 'Yellow' } },
    { Text = '  ' .. T('AI is thinking…', 'AI 思考中…', 'AI 思考中…') .. '  ' },
  })
  local args, why = ai_command('ask', '--env', env)
  if not args then
    window:set_right_status('')
    window:toast_notification('WezTerm AI', why, nil, 10000)
    return
  end
  local ctx_file = AI_DIR .. '/ctx-' .. os.time() .. '-' .. math.random(100000, 999999) .. '.json'
  local f = io.open(ctx_file, 'w')
  if f then
    f:write(wezterm.json_encode(collect_context(pane, env, groups)))
    f:close()
    table.insert(args, '--ctx')
    table.insert(args, ctx_file)
  end
  table.insert(args, '--')   -- 問題以 - 開頭時不被當成引數
  table.insert(args, query)
  local ok, out, err = wezterm.run_child_process(args)
  window:set_right_status('')

  local parsed_ok, res = pcall(wezterm.json_parse, out or '')
  if not (ok and parsed_ok and type(res) == 'table') then
    window:toast_notification('WezTerm AI', T('The AI failed: ', '呼叫失敗：', '调用失败：') .. tostring(err ~= '' and err or out), nil, 8000)
    return
  end
  if not res.ok and is_missing_key(res) then
    show_ai_setup(window, res.error)
    return
  end
  if not res.ok or not res.commands or #res.commands == 0 then
    window:toast_notification('WezTerm AI', T('The AI gave no command: ', 'AI 沒有給出命令：', 'AI 没有给出命令：') .. tostring(res.error or T('empty answer', '空結果', '空结果')), nil, 8000)
    return
  end
  show_ai_results(window, pane, env, is_shell, query, res.commands)
end

local function show_search_results(window, pane, env, is_shell, query, hits, groups)
  local choices, lookup = { { id = 'ai', label = T('Ask AI: ', '讓 AI 回答：', '让 AI 回答：') .. query } }, {}
  for i, h in ipairs(hits) do
    local id = tostring(i)
    lookup[id] = h.item
    table.insert(choices, { id = id, label = snippet_label(h.item, h.group) })
  end
  table.insert(choices, { id = 'retry', label = T('↻ Type something else', '↻ 重新輸入', '↻ 重新输入') })

  window:perform_action(act.InputSelector {
    title = T('Commands · ', '命令 · 搜尋：', '命令 · 搜索：') .. query .. env_title(env, pane_tui[pane:pane_id()]),
    choices = choices,
    description = T('Enter or click: choose   Esc: close   /: filter   ✎ inserts   ▶ runs', 'Enter/單擊 = 選擇   Esc = 關閉   / = 繼續過濾   ✎ 填入命令列  ▶ 直接執行', 'Enter/单击 = 选择   Esc = 关闭   / = 继续过滤   ✎ 填入命令行  ▶ 直接执行'),
    fuzzy_description = T('Filter: ', '過濾：', '过滤：'),
    action = wezterm.action_callback(function(win, p, id)
      if not id then
        return
      end
      if id == 'ai' then
        run_ai(win, p, env, is_shell, query, groups)
      elseif id == 'retry' then
        open_command_panel(win, p, query)
      elseif lookup[id] then
        send_snippet(p, lookup[id], env, is_shell, win)
        log_usage(env, lookup[id], 'snippet')
      end
    end),
  }, pane)
end

-- group_index 為 nil 時列出全部分組的命令（模糊搜尋模式）
local function show_snippets(window, pane, groups, group_index)
  local env, is_shell = pane_env(pane)
  local choices, lookup = {}, {}
  if group_index then
    table.insert(choices, { id = 'back', label = T('← Back to groups', '← 返回分組', '← 返回分组') })
  end
  for i, g in ipairs(groups) do
    if group_index == i or (not group_index and group_matches(g, env)) then
      for j, item in ipairs(g.items or {}) do
        local id = i .. ':' .. j
        lookup[id] = item
        table.insert(choices, {
          id = id,
          label = snippet_label(item, not group_index and g.group or nil),
        })
      end
    end
  end

  window:perform_action(act.InputSelector {
    title = (T('Commands · ', '命令 · ', '命令 · ')
      .. (group_index and groups[group_index].group or T('All', '全部', '全部'))) .. env_title(env, pane_tui[pane:pane_id()]),
    choices = choices,
    fuzzy = not group_index,
    description = T('Enter or click: choose   Esc: close   /: search   ✎ inserts   ▶ runs', 'Enter/單擊 = 選擇   Esc = 關閉   / = 搜尋   ✎ 填入命令列  ▶ 直接執行', 'Enter/单击 = 选择   Esc = 关闭   / = 搜索   ✎ 填入命令行  ▶ 直接执行'),
    fuzzy_description = T('Search commands: ', '搜尋命令：', '搜索命令：'),
    action = wezterm.action_callback(function(win, p, id)
      if not id then
        return
      end
      if id == 'back' then
        show_snippet_groups(win, p, groups)
      elseif lookup[id] then
        send_snippet(p, lookup[id], env, is_shell, win)
        log_usage(env, lookup[id], 'snippet')
      end
    end),
  }, pane)
end

-- AI 分析常用命令：在新標籤頁裡跑（要 20~60 秒，傳送前會讓你確認），結果寫入 ~/.wezterm-ai/snippets_ai.lua
local function analyze_with_ai(window, pane)
  local args, why = ai_command('analyze', '--pause')
  if not args then
    window:toast_notification('WezTerm AI', why, nil, 10000)
    return
  end
  if IS_WIN then
    -- wezterm-gui.exe 是視窗程式，自己沒有控制檯：經 cmd 執行，它接上 cmd 的控制檯才能顯示、能按 Enter
    table.insert(args, 1, '/c')
    table.insert(args, 1, 'cmd.exe')
  end
  window:perform_action(act.SpawnCommandInNewTab {
    domain = { DomainName = 'local' },
    args = args,
  }, pane)
end

show_snippet_groups = function(window, pane, groups)
  groups = groups or load_snippets(window)
  if not groups then
    return
  end
  local env = pane_env(pane)
  local choices = {
    { id = 'search', label = T('Search commands or ask AI', '搜尋命令或問 AI', '搜索命令或问 AI') },
    { id = 'all', label = T('All commands', '全部命令', '全部命令') },
    { id = 'ai_analyze', label = T('Let AI collect your frequent commands', '讓 AI 整理常用命令', '让 AI 整理常用命令') },
  }
  for i, g in ipairs(groups) do
    if group_matches(g, env) then
      table.insert(choices, {
        id = tostring(i),
        label = pad(g.group, 28) .. #(g.items or {}) .. T('', ' 條', ' 条'),
      })
    end
  end

  window:perform_action(act.InputSelector {
    title = T('Commands · Groups', '命令 · 分組', '命令 · 分组') .. env_title(env, pane_tui[pane:pane_id()]),
    choices = choices,
    description = T('Enter or click: open   Esc: close   /: search', 'Enter/單擊 = 開啟   Esc = 關閉   / = 搜尋', 'Enter/单击 = 打开   Esc = 关闭   / = 搜索'),
    fuzzy_description = T('Search groups: ', '搜尋分組：', '搜索分组：'),
    action = wezterm.action_callback(function(win, p, id)
      if not id then
        return
      end
      if id == 'search' then
        open_command_panel(win, p, nil)
      elseif id == 'all' then
        show_snippets(win, p, groups, nil)
      elseif id == 'ai_analyze' then
        analyze_with_ai(win, p)
      else
        show_snippets(win, p, groups, tonumber(id))
      end
    end),
  }, pane)
end

-- 輸入框的 ↑/↓ 歷史：PromptInputLine 每次開啟都是空歷史（overlay/prompt.rs 裡 BasicHistory::default()），
-- 所以開啟時臨時啟用 key table cmd_panel_hist，↑/↓ 由 Lua 處理：End + Ctrl+U 清空，再逐字 SendKey 填入歷史問題。
-- 輸入框是不在 mux 裡的 overlay 窗格，對它調 pane 方法會報錯，藉此區分“輸入框裡”和“普通窗格”。
local PROMPT_HISTORY_FILE = AI_DIR .. '/prompt_history.json'
local PROMPT_HISTORY_MAX = 100
local prompt_hist = { active = false, list = {}, idx = 0 }

local function load_prompt_history()
  local f = io.open(PROMPT_HISTORY_FILE, 'r')
  if not f then
    -- 第一次用：從 usage.jsonl 裡取以前問過 AI 的問題（新的在前）
    local list, seen = {}, {}
    local u = io.open(AI_DIR .. '/usage.jsonl', 'r')
    if u then
      for l in u:lines() do
        local ok, rec = pcall(wezterm.json_parse, l)
        if ok and type(rec) == 'table' and type(rec.query) == 'string' and not seen[rec.query] then
          seen[rec.query] = true
          table.insert(list, 1, rec.query)
        end
      end
      u:close()
    end
    return list
  end
  local text = f:read('*a')
  f:close()
  local ok, list = pcall(wezterm.json_parse, text)
  return (ok and type(list) == 'table') and list or {}
end

local function save_prompt_history(line)
  local list = { line }
  for _, q in ipairs(load_prompt_history()) do
    if q ~= line and #list < PROMPT_HISTORY_MAX then
      table.insert(list, q)
    end
  end
  local f = io.open(PROMPT_HISTORY_FILE, 'w') or (make_dir(AI_DIR) and io.open(PROMPT_HISTORY_FILE, 'w'))
  if f then
    f:write(wezterm.json_encode(list))
    f:close()
  end
end

local function is_overlay_pane(pane)
  return not pcall(function()
    return pane:get_domain_name()
  end)
end

local function prompt_history_step(delta, passthrough_key)
  return wezterm.action_callback(function(win, p)
    if not prompt_hist.active or not is_overlay_pane(p) then
      -- 不在我們的輸入框裡（例如 InputSelector，或切到了別的標籤頁）：按鍵原樣交還
      win:perform_action(act.SendKey { key = passthrough_key }, p)
      return
    end
    local n = #prompt_hist.list
    local idx = math.max(0, math.min(n, prompt_hist.idx + delta))
    if idx == prompt_hist.idx then
      return
    end
    prompt_hist.idx = idx
    local keys = { act.SendKey { key = 'End' }, act.SendKey { key = 'U', mods = 'CTRL' } }
    if idx > 0 then
      for _, c in utf8.codes(prompt_hist.list[idx]) do
        table.insert(keys, act.SendKey { key = utf8.char(c) })
      end
    end
    win:perform_action(act.Multiple(keys), p)
  end)
end

config.key_tables = config.key_tables or {}
config.key_tables.cmd_panel_hist = {
  { key = 'UpArrow', action = prompt_history_step(1, 'UpArrow') },
  { key = 'DownArrow', action = prompt_history_step(-1, 'DownArrow') },
}

-- 統一入口：輸入框 → 瀏覽分組 / 本地搜尋 / 問 AI
open_command_panel = function(window, pane, initial)
  local env, is_shell = pane_env(pane)
  prompt_hist.list = load_prompt_history()
  prompt_hist.idx = 0
  prompt_hist.active = true
  window:perform_action(act.ActivateKeyTable { name = 'cmd_panel_hist', one_shot = false }, pane)
  window:perform_action(act.PromptInputLine {
    description = wezterm.format {
      { Foreground = { AnsiColor = 'Aqua' } },
      { Text = T('Search commands, or ask AI in a sentence', '搜尋命令，或用一句話問 AI', '搜索命令，或用一句话问 AI') .. env_title(env, pane_tui[pane:pane_id()]) },
      { Foreground = { AnsiColor = 'Grey' } },
      { Text = '\r\n' .. T('Enter: search   ? first: ask AI   ↑↓: history   empty: groups   Esc: cancel', 'Enter 搜尋   ? 開頭問 AI   ↑↓ 歷史   留空看分組   Esc 取消', 'Enter 搜索   ? 开头问 AI   ↑↓ 历史   留空看分组   Esc 取消') },
    },
    prompt = '> ',
    initial_value = initial,
    action = wezterm.action_callback(function(win, p, line)
      prompt_hist.active = false
      win:perform_action(act.PopKeyTable, p)
      if line == nil then
        return
      end
      local groups = load_snippets(win)
      if not groups then
        return
      end
      line = line:gsub('^%s+', ''):gsub('%s+$', '')
      if line == '' then
        show_snippet_groups(win, p, groups)
        return
      end
      save_prompt_history(line)
      local ai_query = line:match('^%?%s*(.+)$') or line:match('^？%s*(.+)$')
      if ai_query then
        run_ai(win, p, env, is_shell, ai_query, groups)
        return
      end
      -- vim、REPL 這類程式裡 shell 命令沒法用，不搜命令庫，直接問 AI
      local tui = pane_tui[p:pane_id()]
      local hits = (tui and tui.snippets == false) and {} or search_snippets(groups, env, line)
      if #hits == 0 then
        run_ai(win, p, env, is_shell, line, groups)
      else
        show_search_results(win, p, env, is_shell, line, hits, groups)
      end
    end),
  }, pane)
end

local function open_command_panel_action(window, pane)
  open_command_panel(window, pane, nil)
end

-- 側邊欄 AI 檢視（261202）：自編譯版右側側邊欄豎條的第二格，一個迷你 AI 對話方塊。
-- 後端是程式內建的 AI（__ai chat，同一個 AI 介面、同一套本機 bash 規則和命令核對）。WezTerm 在兩個時候來問 Lua：
--   sidebar-ai-context  發訊息時：返回當前窗格環境的 JSON（和 Alt+S 同一套識別：本機/遠端、shell、TUI、
--                       收藏的命令），螢幕取最近 120 行，讓 AI 看到上一條命令的執行結果
--   sidebar-ai-fill     點命令卡片的“執行”或“填入終端”時：和 Alt+S 選中 AI 候選一樣填進終端——shell 先清空當前行，
--                       TUI 裡 ! 開頭的先敲 !，# 開頭的快捷鍵說明只彈通知。這裡只填不回車：第 5 個引數 run 為 true
--                       （點“執行”，12-02 23:30 起）時，WezTerm 在這個函式返回後自己按 Enter（走終端的按鍵通道，
--                       不會搶在貼上前面；這裡 send_text('\r') 可能比 send_paste 先到），再等命令跑完把螢幕發給 AI。
--                       帶 <佔位> 的命令是“填入終端”，run 為 false
-- 沒有這兩個處理函式時 WezTerm 自己湊一份簡單的環境（目錄、標題、螢幕），填入就直接貼上。
wezterm.on('sidebar-ai-context', function(window, pane)
  local env, is_shell = pane_env(pane)
  local ctx = collect_context(pane, env, load_snippets(window))
  local ok, text = pcall(function() return pane:get_logical_lines_as_text(120) end)
  if ok and text then
    ctx.screen = text
  end
  ctx.is_shell = is_shell
  return wezterm.json_encode(ctx)
end)

wezterm.on('sidebar-ai-fill', function(window, pane, cmd, desc, run)
  local env, is_shell = pane_env(pane)
  local item = { name = desc or '', cmd = cmd, src = 'ai' }
  send_snippet(pane, item, env, is_shell, window)
  log_usage(env, item, 'sidebar-ai')
  return true
end)

-- Ctrl+Q 用：只關閉當前視窗，其他視窗不受影響
-- 自編譯版的所有視窗在同一個程序裡，QuitApplication 會不提示就關掉全部視窗，所以不用它。
-- WezTerm 沒有“關閉視窗”動作，這裡逐個關閉標籤，最後一個關掉後視窗自動消失。
-- SSH 標籤（multiplexing = 'WezTerm'）直接關閉會殺掉遠端會話，所以和 Ctrl+Shift+W 一樣先斷開（DetachDomain）。
-- 斷開按伺服器算：同一臺伺服器在其他視窗裡的標籤也會一起斷開，遠端會話都保留。
local function close_current_window(window, _)
  local mux_win = window:mux_window()
  local function tabs()
    -- 標籤全是 SSH 時，斷開後視窗已經不存在，這時當作沒有標籤
    local ok, list = pcall(function() return mux_win:tabs() end)
    return ok and list or {}
  end

  -- 先記下用到哪些伺服器，再統一斷開：斷開會把這臺伺服器的標籤一起移除，
  -- 邊遍歷邊斷開會讀到已經不存在的標籤
  local names = {}
  for _, tab in ipairs(tabs()) do
    for _, p in ipairs(tab:panes()) do
      names[p:get_domain_name()] = true
    end
  end
  names['local'] = nil
  for name in pairs(names) do
    local domain = wezterm.mux.get_domain(name)
    if domain and domain:state() == 'Attached' then
      -- WSL 這類不能斷開的域會報錯，留給下面當普通標籤關閉
      pcall(function() domain:detach() end)
    end
  end

  -- CloseCurrentTab 關的是視窗當前啟用的標籤，所以每次都重新取
  for _ = 1, #tabs() do
    local ok, tab = pcall(function() return mux_win:active_tab() end)
    if not ok or not tab then break end
    window:perform_action(act.CloseCurrentTab { confirm = false }, tab:active_pane())
  end
end

-- =================================================
-- 5.6 設定（261203 起在右側側邊欄裡）：豎條最下面的齒輪，或 Ctrl+Shift+,（macOS Cmd+,）
-- =================================================
-- 261115–261202 設定是一個單獨的標籤頁，裡面是一層層選單；261203 起整個搬進側邊欄的“設定”欄，
-- 不再開標籤頁。側邊欄只管畫，內容由這裡的 sidebar-settings 事件給（第 5.7 節末尾）：
--   外觀   深色/淺色/跟隨系統、主題、半透明（第 0、3 節）：寫進 ~/.wezterm-theme.json；
--          字號寫進配置檔案 ~/.wezterm.lua 的 config.font_size 那一行（261214）。都重新載入配置，所有視窗一起變
--   AI     幾家 OpenAI 相容的服務（出廠 OpenAI、OpenRouter，可以改、刪、新增），點一下切換（261215）。
--          存在配置檔案 ~/.wezterm.lua 的“AI 服務”那一段（第 0 節末尾），不再寫 ~/.wezterm-ai/.env；
--          以前 .env 裡的設定第一次開啟設定時搬過來。每個框改完點別處、Tab 或 Enter 就儲存；
--          查到的模型列表可搜尋，最多兩行，滾輪翻。測試連線、查模型由程式內建的 AI 做
--   會話   重啟（有窗格在忙時列出來，點一下跳過去）、取消重啟、恢復視窗
--   配置檔案 用的是內建配置還是自己的 ~/.wezterm.lua；可以替你建一份自己的
--   快捷鍵 一覽
-- 齒輪只在側邊欄豎條上，標籤欄上不顯示（這份配置只跟帶側邊欄設定的自編譯版一起發）
local SIDEBAR_HAS_SETTINGS = true
pcall(function() config.show_settings_button_in_tab_bar = not SIDEBAR_HAS_SETTINGS end)

local session = {}   -- 重啟恢復，第 5.7 節填進去

-- 以前的設定標籤頁記在 wezterm.GLOBAL 裡（settings_tab_<窗格號>）。換版本前開著的設定頁
-- 重啟時照舊不存，所以這兩個函式留著
local CLOSING = 'closing'

local function settings_key(pane_id)
  return 'settings_tab_' .. tostring(pane_id)
end

local function is_settings_pane(pane)
  return wezterm.GLOBAL[settings_key(pane:pane_id())] ~= nil
end

local function settings_busy(window, text)
  window:set_right_status(text and wezterm.format {
    { Foreground = { AnsiColor = 'Yellow' } },
    { Text = '  ⚙ ' .. text .. '  ' },
  } or '')
end

-- 調程式內建 AI 的設定子命令：成功返回結果表，失敗返回 nil 和原因。
-- busy_text 為 nil 時不動標籤欄右邊（那裡可能正顯示著“等窗格空閒後重啟”）
local function ai_settings_call(window, busy_text, args)
  if busy_text then
    settings_busy(window, busy_text)
  end
  local cmd, why = ai_command(table.unpack(args))
  if not cmd then
    if busy_text then
      settings_busy(window, nil)
    end
    return nil, why
  end
  local _, out, err = wezterm.run_child_process(cmd)
  if busy_text then
    settings_busy(window, nil)
  end
  local ok, res = pcall(wezterm.json_parse, out or '')
  if not (ok and type(res) == 'table') then
    return nil, (err and err ~= '') and err or (out ~= '' and out or T('no output', '沒有輸出', '没有输出'))
  end
  if not res.ok then
    return nil, tostring(res.error)
  end
  return res
end

-- 齒輪和 Ctrl+Shift+, 的入口：側邊欄顯示“設定”，已經顯示著就收起
local function open_settings(window, pane)
  local ok, err = pcall(function() window:show_sidebar('settings', true) end)
  if not ok then
    window:toast_notification('WezTerm',
      T('The settings need a newer WezTerm, restart it first', '這個版本的 WezTerm 還沒有側邊欄設定，重啟換上新版再用', '这个版本的 WezTerm 还没有侧边栏设置，重启换上新版再用')
        .. ' (' .. tostring(err) .. ')', nil, 8000)
  end
end

-- 標籤欄齒輪（沒有側邊欄的版本才顯示）：左鍵、右鍵都開啟設定；return false 不讓 WezTerm 再做預設動作
wezterm.on('settings-button-click', function(window, pane, button)
  if button ~= 'Middle' then
    open_settings(window, pane)
  end
  return false
end)

-- =================================================
-- 5.7 重啟恢復（261115）：像 Chrome 更新那樣，重啟後所有視窗照原樣回來
-- =================================================
-- 設定裡的“重啟”：先儲存所有視窗、標籤、分屏、目錄、螢幕內容和 Claude Code / pi 會話，
-- 有窗格在忙就等它空閒，然後程式自己再啟動一份（wezterm.spawn_replacement，新的那份等這個程序退出才開視窗），
-- 這個程序退出。裝過新版的話，起來的就是新版。
-- 新程序的 gui-startup 照原樣恢復：Claude Code 窗格執行 claude --resume <會話 ID>，pi 窗格執行
-- pi --session <會話檔案>，shell 窗格回到原來的目錄，原來螢幕上的內容重新顯示出來（只能看，不能再操作）。
-- 平時最多每 5 分鐘也存一次（視窗有動靜時才存）：WezTerm 崩潰、電腦重啟後，設定裡的“恢復視窗”能開啟上次的樣子。
-- 恢復不了的是正在跑的程式本身（編譯、REPL、vim 裡沒儲存的內容），所以重啟前要等空閒。
--
-- 檔案都在 ~/.wezterm-session/（測試時用 WEZTERM_SESSION_DIR 換目錄）：
--   session.json        這個程序最近一次儲存的樣子
--   last-session.json   上一個程序最後儲存的樣子（這個程序第一次儲存時，把上一個程序留下的 session.json 改名過來）
--   restore-pending     重啟前寫下，新程序的 gui-startup 看到它就自動恢復，恢復前刪掉
--   agents/<程序號>-<窗格號>.json   Claude Code hook 和 pi 擴充套件寫的（裝了才有）：窗格里是哪個會話、忙不忙
local SESSION_DIR = (os.getenv('WEZTERM_SESSION_DIR') or (wezterm.home_dir .. '/.wezterm-session')):gsub('\\', '/')
local SESSION_FILE = SESSION_DIR .. '/session.json'
local LAST_SESSION_FILE = SESSION_DIR .. '/last-session.json'
local RESTORE_PENDING = SESSION_DIR .. '/restore-pending'
local AGENTS_DIR = SESSION_DIR .. '/agents'
local SAVE_EVERY = 300        -- 自動儲存的間隔（秒）
local SCREEN_LINES = 1000     -- 每個 shell 窗格最多存多少行螢幕內容
local GUI_PID = wezterm.procinfo.pid()
-- 測試時換成假的 claude、pi（DevWezTerm\test\restart.py）
local AGENT_CMD = {
  claude = os.getenv('WEZTERM_SESSION_CLAUDE') or 'claude',
  pi = os.getenv('WEZTERM_SESSION_PI') or 'pi',
}

local function read_text(path)
  local f = io.open(path, 'rb')
  if not f then
    return nil
  end
  local s = f:read('a')
  f:close()
  return s
end

local function read_json(path)
  local s = read_text(path)
  if not s or s == '' then
    return nil
  end
  local ok, v = pcall(wezterm.json_parse, s)
  return ok and type(v) == 'table' and v or nil
end

-- 先寫臨時檔案再換上去：寫到一半崩潰，留下的也是完整的舊檔案
local function write_text(path, text)
  local tmp = path .. '.tmp'
  local f, err = io.open(tmp, 'wb')
  if not f then
    return false, err
  end
  f:write(text)
  f:close()
  os.remove(path)
  return os.rename(tmp, path)
end

local ensure_dir = make_dir

local function ensure_session_dir()
  if not wezterm.GLOBAL.session_dir_ok then
    wezterm.GLOBAL.session_dir_ok = ensure_dir(SESSION_DIR)
  end
  return wezterm.GLOBAL.session_dir_ok
end

local function title_icon(title)
  return (title or ''):match('^([\xC2-\xF4][\x80-\xBF]*) ')
end

local function agent_record(pane_id)
  return read_json(AGENTS_DIR .. '/' .. GUI_PID .. '-' .. pane_id .. '.json')
end

-- 當前目錄來自 ~/.bashrc 的 OSC 7，形如 /D:/xxx，去掉開頭的斜槓
local function local_cwd(pane)
  local ok, url = pcall(function() return pane:get_current_working_dir() end)
  if ok and url and url.file_path and url.file_path ~= '' then
    return (url.file_path:gsub('^/(%a:)', '%1'))
  end
end

-- Git Bash 裡在跑的程式。WezTerm 看不到 MSYS 程式（sleep、ssh、vim、less 這類 Git 自帶的）：
--   1. 它找前臺程序時跳過沒有控制檯的子程序（mux/src/localpane.rs find_youngest）；
--   2. 從 shell 往下找也找不到：bash 先 fork 出一個 bash.exe，它 exec 成 sleep.exe 後自己就退出了，
--      Windows 記的 sleep.exe 的父程序已經不存在，父子關係只在 MSYS 自己的程序表裡。
-- 所以問 Git 自帶的 ps（一次約 50 毫秒）：WINPID 一列對上窗格里 shell 的程序號，再順著 PPID 往下找。
-- 同一秒內只問一次，所有窗格共用
local MSYS_PS = GIT_ROOT and ((GIT_ROOT:gsub('\\', '/')) .. '/usr/bin/ps.exe') or nil
local msys_cache = { at = -1 }

local function msys_procs()
  if not MSYS_PS then
    return nil
  end
  local now = os.time()
  if msys_cache.at == now then
    return msys_cache.procs
  end
  local procs
  local ok, success, out = pcall(wezterm.run_child_process, { MSYS_PS })
  if ok and success and out then
    procs = { by_winpid = {}, kids = {} }
    for line in out:gmatch('[^\r\n]+') do
      -- 例：    11691   11690   11691       4336  ?   197609 19:51:05 /usr/bin/sleep（開頭可能多一個狀態字母）
      local pid, ppid, winpid, rest = line:match('^%s*%a?%s+(%d+)%s+(%d+)%s+%d+%s+(%d+)%s+%S+%s+%d+%s+(.*)$')
      if pid then
        local p = { pid = tonumber(pid), name = proc_base(rest:match('(/.*)$') or rest) }
        procs.by_winpid[tonumber(winpid)] = p
        local list = procs.kids[tonumber(ppid)] or {}
        table.insert(list, p)
        procs.kids[tonumber(ppid)] = list
      end
    end
  end
  msys_cache.at, msys_cache.procs = now, procs
  return procs
end

-- 窗格程序鏈裡的 shell 底下，第一個不是 shell 的 MSYS 程式名；沒有返回 nil
local function msys_program(chain)
  -- 只有 Git Bash 需要：macOS、Linux 上前臺程序本來就準
  local procs = IS_WIN and msys_procs()
  if not procs then
    return nil
  end
  local function walk(pid, depth)
    for _, k in ipairs(procs.kids[pid] or {}) do
      if not SHELL_PROCS[k.name] then
        return k.name
      end
      local found = depth < 8 and walk(k.pid, depth + 1)
      if found then
        return found
      end
    end
  end
  for _, info in ipairs(chain) do
    local p = procs.by_winpid[info.pid]
    local found = p and walk(p.pid, 0)
    if found then
      return found
    end
  end
end

-- 窗格里在跑什麼、忙不忙：
--   kind = claude / pi / shell / other（別的程式）/ remote（SSH 域，遠端會話一直在伺服器上）
--   busy = true 在幹活，false 空閒，nil 看不出來（裝擴充套件之前就開著的 pi）
-- Claude Code 先看標題開頭的圖示：✳ 是空閒，◐、⠂ 這類轉圈的是在幹活；
-- 標題裡沒有圖示時，看 hook 記的（發訊息時記“忙”，回答完的 Stop 記“空閒”）
local function pane_state(pane)
  if pane:get_domain_name() ~= 'local' then
    return { kind = 'remote', busy = false }
  end
  local chain = process_chain(pane)
  local program
  for _, info in ipairs(chain) do
    local name = proc_base(info.name)
    if not SHELL_PROCS[name] then
      program = name
      break
    end
  end
  local title = pane:get_title()
  local rec = agent_record(pane:pane_id())
  -- 程式自己報的狀態（OSC 7501，見第 9 節 format-tab-title 前面）最準，有就先用它；
  -- 等你批准、回答也算忙：這時重啟，它手上這一輪就丟了
  local reported = pane:get_user_vars().program_status or ''
  local reported_busy = reported == 'working' or reported == 'blocked'
  if program == 'claude' then
    local s = { kind = 'claude', program = program }
    local icon = title_icon(title)
    if reported ~= '' then
      s.busy = reported_busy
    elseif icon == '✳' then
      s.busy = false
    elseif icon then
      s.busy = true
    elseif rec and rec.tool == 'claude' then
      s.busy = rec.busy
    end
    if rec and rec.tool == 'claude' then
      s.session, s.cwd, s.transcript = rec.session_id, rec.cwd, rec.transcript
    end
    return s
  end
  if not program and #chain > 0 then
    program = msys_program(chain)
  end
  if program and ((rec and rec.tool == 'pi') or title:match('^π ')) then
    local s = { kind = 'pi', program = program }
    if rec and rec.tool == 'pi' then
      s.busy, s.session, s.cwd = rec.busy, rec.session_file, rec.cwd
    end
    if reported ~= '' then
      s.busy = reported_busy
    end
    return s
  end
  if not program then
    return { kind = 'shell', busy = false }
  end
  return { kind = 'other', program = program, busy = true }
end

-- 螢幕內容（帶顏色），去掉末尾沒用到的空行
local function screen_text(pane)
  local ok, text = pcall(function() return pane:get_lines_as_escapes(SCREEN_LINES) end)
  if not ok or type(text) ~= 'string' then
    return nil
  end
  local lines = wezterm.split_by_newlines(text)
  while #lines > 0 and lines[#lines]:gsub('\27%[[%d;]*m', ''):match('^%s*$') do
    table.remove(lines)
  end
  return #lines > 0 and table.concat(lines, '\n') or nil
end

-- Claude Code 要回到啟動它的那個目錄才 --resume 得到：會話按啟動目錄存在
-- ~/.claude/projects/<目錄名裡不是字母數字的字元都換成 -> 下。hook 記的 cwd 會跟著
-- Claude Code 的 Bash 工具 cd 走（實測 6 個會話裡 1 個已經不是啟動目錄），
-- 所以拿窗格的目錄、hook 記的目錄去對 transcript 所在的資料夾名，對上的才是
local function claude_dir(pane, st)
  local want = (st.transcript or ''):match('([^\\/]+)[\\/][^\\/]+$')
  local here = local_cwd(pane)
  local function name(path)
    return (path:gsub('[\1-\127\194-\244][\128-\191]*', function(c)   -- 一個 UTF-8 字元
      return c:match('^%w$') and c or '-'
    end)):lower()
  end
  for _, c in ipairs { here, st.cwd } do
    if want and c and name(c) == want:lower() then
      return c
    end
  end
  return here or st.cwd
end

local function capture(reason)
  local snap = {
    version = 1, reason = reason, saved_at = os.date('%Y-%m-%d %H:%M:%S'),
    pid = GUI_PID, wezterm = wezterm.version, windows = {}, domains = {},
  }
  local domains = {}
  for _, mw in ipairs(wezterm.mux.all_windows()) do
    local w = { workspace = mw:get_workspace(), tabs = {} }
    local gw = mw:gui_window()
    if gw then
      local ok, d = pcall(function() return gw:get_dimensions() end)
      if ok and d then
        w.pixel_width, w.pixel_height = d.pixel_width, d.pixel_height
        w.maximized, w.full_screen = d.is_maximized, d.is_full_screen
      end
      -- get_position 是自編譯版第 13 個提交加的，舊版沒有：恢復時視窗開在滑鼠所在的地方
      local okp, pos = pcall(function() return gw:get_position() end)
      if okp and pos then
        w.x, w.y = pos.x, pos.y
      end
    end
    local back_to   -- 啟用的是設定頁時，恢復後啟用開啟設定頁之前的那個標籤
    local saved_tabs = {}
    for _, ti in ipairs(mw:tabs_with_info()) do
      -- 剛關掉的標籤可能還在列表裡，再問它會報“tab id not found”，當它沒有窗格
      local okp, infos = pcall(function() return ti.tab:panes_with_info() end)
      local okt, title = pcall(function() return ti.tab:get_title() end)
      local t = { title = okt and title or '', active = ti.is_active, panes = {} }
      local has_local = false
      for _, info in ipairs(okp and infos or {}) do
        local p = info.pane
        -- 設定頁不存（第 5.6 節）：恢復出來只是一個空的 cmd。只有設定頁的標籤因此也不存
        if is_settings_pane(p) then
          if ti.is_active then
            back_to = wezterm.GLOBAL[settings_key(p:pane_id())]
          end
        else
          local st = pane_state(p)
          local e = {
            left = info.left, top = info.top, width = info.width, height = info.height,
            active = info.is_active, zoomed = info.is_zoomed, kind = st.kind,
            program = st.program, title = p:get_title(),
            cwd = st.kind == 'claude' and claude_dir(p, st) or st.cwd or local_cwd(p),
          }
          if st.kind == 'remote' then
            e.domain = p:get_domain_name()
            domains[e.domain] = true
          else
            has_local = true
            if st.kind == 'claude' or st.kind == 'pi' then
              e.session = st.session
            else
              e.screen = screen_text(p)
            end
          end
          table.insert(t.panes, e)
        end
      end
      -- 全是 SSH 的標籤不存：重新連上伺服器時，伺服器那邊的標籤自己會回來
      if has_local then
        table.insert(w.tabs, t)
        saved_tabs[ti.tab:tab_id()] = t
      end
    end
    if back_to and saved_tabs[back_to] then
      saved_tabs[back_to].active = true
    end
    if #w.tabs > 0 then
      table.insert(snap.windows, w)
    end
  end
  for name in pairs(domains) do
    table.insert(snap.domains, name)
  end
  return snap
end

-- 刪掉已經不在的 WezTerm 程序留下的會話記錄：重啟後窗格號從頭編，舊記錄沒用了
local function clean_agents()
  local ok, files = pcall(wezterm.read_dir, AGENTS_DIR)
  if not ok then
    return
  end
  for _, path in ipairs(files) do
    local pid = tonumber(path:match('[/\\](%d+)%-%d+%.json$'))
    if pid and pid ~= GUI_PID then
      local info = wezterm.procinfo.get_info_for_pid(pid)
      if not (info and proc_base(info.name) == 'wezterm-gui') then
        os.remove(path)
      end
    end
  end
end

local function save_session(reason)
  if not ensure_session_dir() then
    return false, T('Cannot create ', '建不了 ', '建不了 ') .. SESSION_DIR
  end
  local g = wezterm.GLOBAL
  if not g.session_rotated then
    -- 這個程序第一次儲存：上一個程序留下的 session.json 改名成 last-session.json，崩潰、關機前的樣子還能恢復
    local old = read_json(SESSION_FILE)
    if old and old.pid ~= GUI_PID then
      os.remove(LAST_SESSION_FILE)
      os.rename(SESSION_FILE, LAST_SESSION_FILE)
    end
    clean_agents()
    g.session_rotated = true
  end
  g.session_saved_at = os.time()
  local snap = capture(reason)
  local ok, err = write_text(SESSION_FILE, wezterm.json_encode(snap))
  return ok, err, snap
end

-- 上一個程序留下的樣子：還沒改名的 session.json，或者 last-session.json
local function previous_session()
  local s = read_json(SESSION_FILE)
  if s and s.pid ~= GUI_PID then
    return s
  end
  return read_json(LAST_SESSION_FILE)
end

local function count_tabs(snap)
  local n = 0
  for _, w in ipairs(snap.windows or {}) do
    n = n + #(w.tabs or {})
  end
  return n
end

-- 按儲存時的位置把一個標籤裡的窗格重新分出來：
-- 找一條從頭切到底的豎線（或橫線）把窗格分成兩組，先把右邊（下邊）那組分出來，兩組再各自往下分。
-- 窗格之間的分隔線佔 1 格。分的大小按比例給，視窗之後改了大小也對得上
local function first_of(list)
  local best = list[1]
  for _, p in ipairs(list) do
    if p.top < best.top or (p.top == best.top and p.left < best.left) then
      best = p
    end
  end
  return best
end

local function span(p, horizontal)
  if horizontal then
    return p.top, p.top + p.height
  end
  return p.left, p.left + p.width
end

local function split_groups(list, horizontal)
  for _, cut in ipairs(list) do
    local _, at = span(cut, horizontal)
    local a, b, fine = {}, {}, true
    for _, p in ipairs(list) do
      local s, e = span(p, horizontal)
      if e <= at then
        table.insert(a, p)
      elseif s >= at + 1 then
        table.insert(b, p)
      else
        fine = false
        break
      end
    end
    if fine and #a > 0 and #b > 0 then
      return a, b
    end
  end
end

local function extent(list, horizontal)
  local lo, hi = math.huge, 0
  for _, p in ipairs(list) do
    local s, e = span(p, horizontal)
    lo, hi = math.min(lo, s), math.max(hi, e)
  end
  return hi - lo
end

-- 原來螢幕上的內容這樣放回去：建窗格時讓它先 cat 出儲存的螢幕，再 exec 成平時的 shell。
-- 不用 pane:inject_output 事後寫進去，那樣不經過 ConPTY：
--   1. 晚了一步的話，bash 的提示符已經先出來了，舊內容寫在了提示符後面（實測 6 次裡 2 次）；
--   2. ConPTY 不知道螢幕上多了這些行，它按自己記的行號移動游標時會錯位。
-- 螢幕內容先寫進 screens/ 下的檔案，cat 完就刪
local SCREENS_DIR = SESSION_DIR .. '/screens'
local RESTORE_BASH, RESTORE_EXEC = (function()
  local prog = config.default_prog
  if type(prog) ~= 'table' or proc_base(prog[1]) ~= 'bash' then
    return nil
  end
  local rest = {}
  for i = 2, #prog do
    table.insert(rest, "'" .. prog[i]:gsub("'", "'\\''") .. "'")
  end
  return prog[1], 'exec bash ' .. table.concat(rest, ' ')
end)()
local screen_seq = 0
-- 窗格先別列印：等整個恢復做完（分屏、改視窗大小）再刪掉這些 .wait 檔案放行。
-- 先列印再改窗格大小的話，ConPTY 和 WezTerm 各自重新折行，行數對不上，
-- 游標錯開一行，說明行被新提示符蓋掉（實測 6 次裡 1 次）
local screen_waits = {}
-- 要最大化的視窗，等整個恢復做完、視窗畫過之後再最大化（261129）。恢復的時候介面執行緒一直在忙，
-- 新視窗一幀都還沒畫；這時就最大化的話，這個視窗從此一直是空白（OpenGL，灰黑一片，截圖是白的），
-- 還原再最大化也救不回來。實測：恢復最大化的視窗必現（右邊豎屏、主屏都一樣），不最大化的大視窗沒事
local pending_maximize = {}
local MAXIMIZE_AFTER = 0.5   -- 恢復做完以後多少秒再最大化

-- 建這個窗格時要執行的命令；nil 就是平時的 shell（Claude Code、pi 窗格之後再打命令）
local function spawn_args(p, snap)
  if p.kind == 'claude' or p.kind == 'pi' or not RESTORE_BASH or not ensure_dir(SCREENS_DIR) then
    return nil
  end
  local when = (snap.saved_at or ''):sub(6, 16)
  local note
  if p.kind == 'remote' then
    note = string.format(T('An SSH pane was here (%s); once connected, it is in its own tab', '這裡原來是 SSH 窗格（%s），連上伺服器後它在自己的標籤裡', '这里原来是 SSH 窗格（%s），连上服务器后它在自己的标签里'),
      tostring(p.domain))
  elseif p.kind == 'other' then
    note = string.format(T('Above: saved %s, while running %s', '以上是 %s 儲存的內容，當時在執行 %s', '以上是 %s 保存的内容，当时在执行 %s'),
      when, tostring(p.program))
  else
    note = string.format(T('Above: saved %s', '以上是 %s 儲存的內容', '以上是 %s 保存的内容'), when)
  end
  -- 開頭先 \27[0m：儲存的最後一行可能沒有收尾的顏色復位，說明行會沾上提示符的顏色
  local text = (p.screen and (p.screen:gsub('\r?\n', '\r\n') .. '\r\n') or '')
    .. '\27[0m\27[2m── ' .. note .. ' ──\27[0m\r\n'
  screen_seq = screen_seq + 1
  local file = SCREENS_DIR .. '/' .. GUI_PID .. '-' .. screen_seq .. '.txt'
  if not write_text(file, text) then
    return nil
  end
  if write_text(file .. '.wait', '') then
    table.insert(screen_waits, file .. '.wait')
  end
  return { RESTORE_BASH, '-c',
    -- 最多等 5 秒
    'i=0; while [ -e "$1.wait" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i+1)); done; '
      .. 'cat "$1"; rm -f "$1" "$1.wait"; ' .. RESTORE_EXEC,
    'wezterm-restore', file }
end

local function layout(obj, list, snap)
  if #list == 1 then
    list[1].obj = obj
    return
  end
  for _, horizontal in ipairs { false, true } do
    local a, b = split_groups(list, horizontal)
    if a then
      -- 分出來的新窗格最後落在 b 的左上角那個（first_of）上，按它來建
      local ok, new = pcall(function()
        return obj:split {
          direction = horizontal and 'Bottom' or 'Right',
          size = extent(b, horizontal) / extent(list, horizontal),
          cwd = first_of(b).cwd,
          args = spawn_args(first_of(b), snap),
        }
      end)
      if ok then
        layout(obj, a, snap)
        layout(new, b, snap)
        return
      end
      break
    end
  end
  -- 分不出來（不該出現）：只恢復左上角那個
  first_of(list).obj = obj
end

-- 窗格分好以後，Claude Code / pi 窗格打進接著原會話的命令。
-- 命令前面空一格：視窗剛改過大小時，Git Bash 偶爾吞掉下一個輸入的字元
-- （實測 8 次裡 1 次 echo 變成 cho），吞掉的是空格就沒事；空格開頭的命令也不進 bash 歷史
local function resume_agent(p)
  local obj = p.obj
  if not obj then
    return
  end
  if p.kind == 'claude' then
    obj:send_text(' ' .. AGENT_CMD.claude .. (p.session and (' --resume ' .. p.session) or ' --continue') .. '\r')
  elseif p.kind == 'pi' then
    obj:send_text(' ' .. AGENT_CMD.pi .. (p.session and (" --session '" .. p.session .. "'") or ' --continue') .. '\r')
  end
end

local function restore_window(w, snap)
  local first = first_of(w.tabs[1].panes)
  -- 一開始就按原來的行列數建視窗，再分屏：先分屏再改視窗大小的話，
  -- 縮掉的寬度全扣在右邊（下邊）那個窗格上，比例就不對了
  local spawn = {
    cwd = first.cwd, workspace = w.workspace, args = spawn_args(first, snap),
    width = extent(w.tabs[1].panes, false), height = extent(w.tabs[1].panes, true),
  }
  if w.x and w.y then
    spawn.position = { x = w.x, y = w.y, origin = 'ScreenCoordinateSystem' }
  end
  local tab, pane, mw = wezterm.mux.spawn_window(spawn)
  local tabs = { { tab = tab, pane = pane, saved = w.tabs[1] } }
  for i = 2, #w.tabs do
    local f = first_of(w.tabs[i].panes)
    local t, p = mw:spawn_tab { cwd = f.cwd, args = spawn_args(f, snap) }
    table.insert(tabs, { tab = t, pane = p, saved = w.tabs[i] })
  end
  local gw = mw:gui_window()
  -- 儲存時最小化的視窗沒有位置（get_position 給 nil），大小也不可信，都按預設開啟
  if gw and w.x and (w.pixel_width or 0) > 0 and (w.pixel_height or 0) > 0 then
    gw:set_inner_size(w.pixel_width, w.pixel_height)
  end
  if gw and w.maximized then
    table.insert(pending_maximize, gw)   -- 見 pending_maximize：不能馬上最大化
  end
  for _, t in ipairs(tabs) do
    layout(t.pane, t.saved.panes, snap)
    if t.saved.title and t.saved.title ~= '' then
      t.tab:set_title(t.saved.title)
    end
    for _, p in ipairs(t.saved.panes) do
      resume_agent(p)
    end
    for _, p in ipairs(t.saved.panes) do
      if p.active and p.obj then
        p.obj:activate()
        if p.zoomed then
          t.tab:set_zoomed(true)
        end
      end
    end
  end
  for _, t in ipairs(tabs) do
    if t.saved.active then
      t.tab:activate()
    end
  end
  return #tabs
end

local function restore_session(snap)
  -- 別的程序留下的螢幕檔案（窗格沒起來，沒輪到 cat 完刪掉）
  local ok_dir, files = pcall(wezterm.read_dir, SCREENS_DIR)
  for _, f in ipairs(ok_dir and files or {}) do
    if not f:gsub('\\', '/'):find('/' .. GUI_PID .. '%-%d+%.txt') then
      os.remove(f)
    end
  end
  local tabs = 0
  for _, w in ipairs((snap and snap.windows) or {}) do
    local ok, n = pcall(restore_window, w, snap)
    if ok then
      tabs = tabs + n
    else
      wezterm.log_error(T('Cannot restore a window: ', '恢復視窗失敗：', '恢复窗口失败：') .. tostring(n))
    end
  end
  for _, name in ipairs((snap and snap.domains) or {}) do
    local d = wezterm.mux.get_domain(name)
    if d then
      pcall(function() d:attach() end)
    end
  end
  -- 改視窗大小（set_inner_size）是非同步的，稍等一下再讓窗格列印原來的螢幕
  local waits = screen_waits
  screen_waits = {}
  wezterm.time.call_after(0.5, function()
    for _, f in ipairs(waits) do
      os.remove(f)
    end
  end)
  local maximize = pending_maximize
  pending_maximize = {}
  if #maximize > 0 then
    wezterm.time.call_after(MAXIMIZE_AFTER, function()
      for _, gw in ipairs(maximize) do
        pcall(function() gw:maximize() end)
      end
    end)
  end
  wezterm.GLOBAL.session_saved_at = os.time()
  -- 恢復過的這份不再出現在“恢復視窗”裡：重啟後它就是上一個程序的 session.json，再選一次會多開一套
  if tabs > 0 then
    wezterm.GLOBAL.restored_saved_at = snap.saved_at
  end
  return tabs
end

-- 裝在 WezTerm 目錄裡的版本，和正在執行的比，就知道裝沒裝新版（裝新版只換檔案，不動執行中的）
local GUI_EXE = wezterm.executable_dir .. (IS_WIN and '\\wezterm-gui.exe' or '/wezterm-gui')

local function installed_version()
  local g = wezterm.GLOBAL
  if g.installed_version_at and os.time() - g.installed_version_at < 30 then
    return g.installed_version
  end
  local ok, success, out = pcall(wezterm.run_child_process, { GUI_EXE, '--version' })
  g.installed_version = ok and success and out and out:match('(%d+%-%d+%-%x+)') or nil
  g.installed_version_at = os.time()
  return g.installed_version
end

-- 等空閒時的提示，寫在每個視窗標籤欄的右邊
local function show_wait_status(text)
  for _, gw in ipairs(wezterm.gui.gui_windows()) do
    gw:set_right_status(text and wezterm.format {
      { Foreground = { AnsiColor = 'Yellow' } },
      { Text = '  ⟳ ' .. text .. '  ' },
    } or '')
  end
end

local function stop_waiting()
  local g = wezterm.GLOBAL
  if g.restart_wait_since then
    g.restart_wait_since, g.restart_wait_token = nil, nil
    show_wait_status(nil)
  end
end

local function restart_now(window)
  stop_waiting()
  local ok, err = save_session('restart')
  if not ok then
    window:toast_notification('WezTerm', T('Not restarted, the windows can\'t be saved: ', '沒重啟，儲存不了視窗：', '没重启，保存不了窗口：') .. tostring(err), nil, 8000)
    return
  end
  write_text(RESTORE_PENDING, tostring(os.time()))
  -- 新的一份由程式自己啟動，命令列和這個程序一樣（--config-file、--class 這些都帶上）
  local spawn = wezterm.spawn_replacement
  local okh, e = false, T('this version of WezTerm can\'t restart itself', '這個版本的 WezTerm 不能自己重啟', '这个版本的 WezTerm 不能自己重启')
  if type(spawn) == 'function' then
    okh, e = pcall(spawn)
  end
  if not okh then
    os.remove(RESTORE_PENDING)
    window:toast_notification('WezTerm', T('Not restarted: ', '沒重啟：', '没重启：') .. tostring(e), nil, 8000)
    return
  end
  -- 用這時啟用的窗格：點“重啟”的那一刻的窗格可能已經關了，perform_action 給它會報“pane id 無效”
  window:perform_action(act.QuitApplication, window:active_pane())
end

local function busy_panes()
  local list = {}
  for _, mw in ipairs(wezterm.mux.all_windows()) do
    for _, tab in ipairs(mw:tabs()) do
      -- 剛關掉的標籤（比如設定頁）可能還在列表裡，再問它會報“tab id not found”，跳過
      local ok, panes = pcall(function() return tab:panes() end)
      for _, p in ipairs(ok and panes or {}) do
        local st = not is_settings_pane(p) and pane_state(p)   -- 設定頁不算在忙
        if st and st.busy ~= false then
          table.insert(list, { pane = p, state = st })
        end
      end
    end
  end
  return list
end

-- 等空閒：每 3 秒查一次，都空了就重啟。不能掛在 update-status 上：它只在視窗有動靜
-- （有輸出、切換焦點、標題變了）之後才再觸發，視窗都安靜時一直不來（實測 10 秒只來了 2 次）
local function wait_loop(token)
  local g = wezterm.GLOBAL
  if not g.restart_wait_since or g.restart_wait_token ~= token then
    return   -- 取消了，或者又開始了一輪新的等待
  end
  local busy = busy_panes()
  if #busy == 0 then
    local gw = wezterm.gui.gui_windows()[1]
    stop_waiting()
    if gw then
      restart_now(gw)
    end
    return
  end
  show_wait_status(string.format(#busy == 1 and T('Restarting when 1 pane is idle', '等 1 個窗格空閒後重啟', '等 1 个窗格空闲后重启')
    or T('Restarting when %d panes are idle', '等 %d 個窗格空閒後重啟', '等 %d 个窗格空闲后重启'), #busy))
  wezterm.time.call_after(3, function() wait_loop(token) end)
end

local function start_waiting()
  local g = wezterm.GLOBAL
  local token = os.time() .. '-' .. math.random(1, 1000000000)
  g.restart_wait_since, g.restart_wait_token = os.time(), token
  wait_loop(token)
end

-- 重新載入配置後，之前的 call_after 都作廢，等待就斷了：標籤欄上還寫著在等，卻再也不重啟，
-- 新的重啟請求也因為“已經在等了”不理。裝新版換掉程式檔案時就會重新載入一次，所以載入時接著等（261226）
if wezterm.GLOBAL.restart_wait_since then
  wezterm.time.call_after(3, function() wait_loop(wezterm.GLOBAL.restart_wait_token) end)
end

local function busy_label(b)
  local st = b.state
  local what
  if st.kind == 'claude' then
    what = st.busy == nil and T('Claude Code, maybe busy', 'Claude Code 看不出忙不忙', 'Claude Code 看不出忙不忙')
      or T('Claude Code is working', 'Claude Code 在幹活', 'Claude Code 在干活')
  elseif st.kind == 'pi' then
    what = st.busy == nil and T('pi, maybe busy', 'pi 看不出忙不忙', 'pi 看不出忙不忙')
      or T('pi is working', 'pi 在幹活', 'pi 在干活')
  else
    what = T('Running ', '在執行 ', '在执行 ') .. tostring(st.program)
  end
  -- 設定頁裡太長會自動換行（261219），標題留到 80 列，截掉了就補個 …
  local title = b.pane:get_title()
  local short = wezterm.truncate_right(title, 80)
  if short ~= title then
    short = short .. '…'
  end
  return what .. T(': ', '：', '：') .. short
end

local function jump_to(pane_id)
  local ok, p = pcall(wezterm.mux.get_pane, pane_id)   -- 窗格已經關了會報錯，不是返回 nil
  if not (ok and p) then
    return
  end
  local tab = p:tab()
  if tab then
    tab:activate()
  end
  p:activate()
  local mw = p:window()
  local gw = mw and mw:gui_window()
  if gw then
    gw:focus()
  end
end

session.waiting = function()
  return wezterm.GLOBAL.restart_wait_since ~= nil
end

session.cancel_wait = function()
  stop_waiting()
end

-- 選單裡“重啟”那一行的說明
-- 新裝了、還沒換上的版本
session.new_version = function()
  local v = installed_version()
  return v and v ~= wezterm.version and v or nil
end

session.previous = function()
  local s = previous_session()
  if s and count_tabs(s) > 0 and s.saved_at ~= wezterm.GLOBAL.restored_saved_at then
    local windows, tabs = #s.windows, count_tabs(s)
    local en = (windows == 1 and '%d window, ' or '%d windows, ') .. (tabs == 1 and '%d tab, %s' or '%d tabs, %s')
    return s, string.format(T(en, '%d 個視窗，%d 個標籤，%s', '%d 个窗口，%d 个标签，%s'),
      windows, tabs, (s.saved_at or ''):sub(6, 16))
  end
end

-- 在忙的窗格：{ pane_id, label }，給側邊欄設定列出來
session.busy = function()
  local list = {}
  for _, b in ipairs(busy_panes()) do
    table.insert(list, { pane_id = b.pane:pane_id(), label = busy_label(b) })
  end
  return list
end

session.start_waiting = function()
  start_waiting()
end

session.restart_now = function(window)
  restart_now(window)
end

session.jump_to = function(pane_id)
  if pane_id then
    jump_to(pane_id)
  end
end

session.restore_previous = function(window)
  local n = restore_session(previous_session())
  if n == 0 then
    window:toast_notification('WezTerm', T('There are no windows to restore', '沒有能恢復的視窗', '没有能恢复的窗口'), nil, 6000)
  end
end

-- 重啟後新程序的 gui-startup 呼叫：有 restore-pending 就照儲存的樣子恢復，恢復了返回 true
session.restore_pending = function()
  local stamp = tonumber(read_text(RESTORE_PENDING) or '')
  if not stamp then
    return false
  end
  os.remove(RESTORE_PENDING)
  -- 太久以前留下的（比如重啟助手當時沒啟動成功）不算
  if os.time() - stamp > 600 then
    return false
  end
  return restore_session(read_json(SESSION_FILE)) > 0
end

-- 側邊欄“設定”欄的內容和操作（第 5.6 節）。側邊欄發來 {"op": "...", "value": "..."}，
-- op：state 只讀；theme 換主題；AI 的（ai_use 切換、ai_add/ai_delete/ai_reset 增刪補回、ai_name/ai_base_url/ai_key/ai_model
-- 改現在那家的一項、models 查模型列表、test 測試連線）見 ai_settings_op；restart（wait/now）重啟；
-- base_url / model / key 改介面地址、模型、API Key；ai_reset 恢復預設；test 測試連線；restart（wait/now）重啟；
-- restart_cancel 取消等待；restore 恢復上次的視窗；jump 跳到在忙的窗格；
-- font_size 改字號（寫進配置檔案，見第 0 節末尾）；make_config 建配置檔案；open_config 開啟它

-- ---- AI 服務的設定（261215）：幾家服務存在配置檔案的“AI 服務”那一段（第 0 節末尾），點一下切換；
-- 每個框改完點別處、Tab 或 Enter 就儲存（側邊欄離開輸入框時自動發過來），不用一項項按 Enter。
-- 查到的模型列表按服務名記在 wezterm.GLOBAL 裡，在設定頁裡列成可搜尋、最多兩行、滾輪翻的選項。
-- 列表平時收起，點“選模型”才展開（GLOBAL.ai_models_open 記著展開的是哪家），點了模型、換了一家就收起。
-- AI 那邊已經排好：能對話的、版本新的、檔次高的在上面；語音、影象、嵌入這類不列出來（others），
-- 但使用者自己填了它們也不算填錯

local function ai_models_key(name)
  return 'ai_models_' .. tostring(name)
end

local function ai_others_key(name)
  return 'ai_models_other_' .. tostring(name)
end

-- 記下 / 清掉 / 改名一家的模型列表（r 是 __ai models 或 test 的結果；nil 就是清掉）
local function set_ai_models(name, r)
  wezterm.GLOBAL[ai_models_key(name)] = r and r.models or nil
  wezterm.GLOBAL[ai_others_key(name)] = r and r.others or nil
  if not r and wezterm.GLOBAL.ai_models_open == name then
    wezterm.GLOBAL.ai_models_open = nil
  end
end

local function rename_ai_models(old, new)
  set_ai_models(new, { models = wezterm.GLOBAL[ai_models_key(old)], others = wezterm.GLOBAL[ai_others_key(old)] })
  set_ai_models(old, nil)
end

-- 這家的模型列表裡有沒有它；還沒查過列表就當有
local function ai_model_known(name, model)
  local models = wezterm.GLOBAL[ai_models_key(name)]
  if not models or #models == 0 then
    return true
  end
  for _, key in ipairs { ai_models_key(name), ai_others_key(name) } do
    for _, m in ipairs(wezterm.GLOBAL[key] or {}) do
      if m == model then
        return true
      end
    end
  end
  return false
end

local function key_tail(key)
  return #key > 12 and (key:sub(1, 3) .. '…' .. key:sub(-4)) or T('too short, is it right?', '太短，可能填錯了', '太短，可能填错了')
end

local function norm_base_url(url)
  url = tostring(url or ''):gsub('^%s+', ''):gsub('%s+$', ''):gsub('/+$', '')
  for _, tail in ipairs { '/chat/completions', '/completions' } do
    if url:sub(-#tail) == tail then
      url = url:sub(1, -#tail - 1):gsub('/+$', '')
    end
  end
  return url
end

-- 設定檔裡還沒有「AI 服務」那一段時（第一次開啟設定）：寫進出廠的 OpenAI、OpenRouter 兩家；
-- 以前在 ~/.wezterm-ai/.env 裡設過的（261204–261214 的版本），併進對應的那一家，或者另加一家。
-- 回傳 (目前使用的那家, 各家, 出錯原因, 剛寫進去時給人看的話)
local function ensure_ai_services(window)
  local active, services = read_ai_services()
  if services then
    return active, services
  end
  services = {}
  for _, p in ipairs(AI_PRESETS) do
    table.insert(services, copy_service(p))
  end
  active = 'OpenAI'
  local note = string.format(T('OpenAI and OpenRouter were added to %s. Enter an API key to use them', '已把 OpenAI、OpenRouter 兩家寫進 %s，填上 API Key 就能用', '已把 OpenAI、OpenRouter 两家写进 %s，填上 API Key 就能用'), CONFIG_FILE)
  local old = ai_settings_call(window, nil, { 'legacy' })
  if old and ((old.api_key or '') ~= '' or (old.base_url or '') ~= '' or (old.model or '') ~= '') then
    -- 以前的預設介面是 OpenAI：沒寫位址的就是它
    local url = norm_base_url((old.base_url or '') ~= '' and old.base_url or 'https://api.openai.com/v1')
    local target
    for _, s in ipairs(services) do
      if norm_base_url(s.base_url) == url then
        target = s
      end
    end
    if not target then
      target = { name = url:match('^https?://([^/]+)') or url, base_url = url, model = '', api_key = '' }
      table.insert(services, target)
    end
    if (old.model or '') ~= '' then target.model = old.model end
    if (old.api_key or '') ~= '' then target.api_key = old.api_key end
    active = target.name
    note = string.format(T('The AI settings in %s were moved to %s. %s is in use; change them here from now on', '以前在 %s 的 AI 設定已搬進 %s，現在用 %s；以後都在這裡改', '以前在 %s 的 AI 设置已搬进 %s，现在用 %s；以后都在这里改'), tostring(old.env_file or '.env'), CONFIG_FILE, active)
  end
  local ok, e = write_ai_services(active, services)
  if not ok then
    return nil, nil, e
  end
  wezterm.GLOBAL.ai_settings_note = note   -- 設定頁下面顯示一次
  return active, services, nil, note
end

local function find_service(services, name)
  for i, s in ipairs(services) do
    if s.name == name then
      return s, i
    end
  end
end

-- 設定頁裡 AI 那一欄
local function ai_settings_section(window)
  local active, services, err, note = ensure_ai_services(window)
  if not services then
    return { title = 'AI', rows = { { kind = 'info', label = T('Cannot read the AI settings', '讀不到 AI 設定', '读不到 AI 设置'), text = tostring(err) } } }
  end
  local cur = find_service(services, active) or services[1]
  local rows = {}
  local opts = {}
  for _, s in ipairs(services) do
    table.insert(opts, { label = s.name, value = s.name })
  end
  table.insert(rows, { kind = 'choice', label = T('In use', '目前使用', '当前使用'), op = 'ai_use',
    value = cur and cur.name or '', options = opts, add = 'ai_add' })

  if cur then
    table.insert(rows, { kind = 'input', label = T('Name', '名稱', '名称'), op = 'ai_name', value = cur.name,
      placeholder = T('A name for it', '給它起個名字', '给它起个名字') })
    table.insert(rows, { kind = 'input', label = T('Address', '地址', '地址'), op = 'ai_base_url', value = cur.base_url,
      placeholder = 'https://api.openai.com/v1' })
    table.insert(rows, { kind = 'input', label = 'API Key', op = 'ai_key', secret = true,
      placeholder = cur.api_key == '' and T('None yet. Paste it here, it saves itself', '還沒有，貼上後自動儲存', '还没有，粘贴后自动保存') or (T('Saved: ', '已存 ', '已存 ') .. key_tail(cur.api_key)) })
    table.insert(rows, { kind = 'input', label = T('Model', '模型', '模型'), op = 'ai_model', value = cur.model,
      placeholder = T('Name of the model', '模型名稱', '模型名称') })
    local models = wezterm.GLOBAL[ai_models_key(cur.name)]
    local open = wezterm.GLOBAL.ai_models_open == cur.name
    if open and models and #models > 0 then
      local mopts = {}
      for _, m in ipairs(models) do
        table.insert(mopts, { label = m, value = m })
      end
      table.insert(rows, { kind = 'models', op = 'ai_model',
        value = cur.model, options = mopts, placeholder = string.format(T('Search %d models', '搜尋 %d 個模型', '搜索 %d 个模型'), #models) })
    end
    local armed = wezterm.GLOBAL.ai_delete_armed == cur.name
    table.insert(rows, { kind = 'buttons', buttons = {
      { text = T('Test', '測試連線', '测试连接'), op = 'test' },
      { text = open and T('Hide models', '收起模型', '收起模型') or T('Models', '選模型', '选模型'), op = 'models', plain = true },
      { text = armed and T('Confirm', '確認刪除', '确认删除') or T('Delete', '刪除', '删除'), op = 'ai_delete', plain = not armed, danger = armed, last = true },
    } })
  end
  local missing = {}
  for _, p in ipairs(AI_PRESETS) do
    if not find_service(services, p.name) then
      table.insert(missing, p.name)
    end
  end
  if #missing > 0 then
    table.insert(rows, { kind = 'buttons', buttons = {
      { text = T('Add back ', '補回 ', '补回 ') .. table.concat(missing, T(', ', '、', '、')), op = 'ai_reset', plain = true },
    } })
  end
  return { title = T('AI', 'AI 服務', 'AI 服务'), rows = rows }
end

-- 查現在這家的模型列表（也就測了介面地址和 key），記下來。返回 (列表, 出錯原因)
local function fetch_ai_models(window, name)
  local r, e = ai_settings_call(window, nil, { 'models' })
  if not r then
    return nil, e
  end
  set_ai_models(name, r)
  return r.models
end

-- 設定頁 AI 那一欄的操作；返回 (ok, 給人看的話, 填的值已經存下了)，交給 done()。不是 AI 的 op 返回 nil
local function ai_settings_op(window, op, value)
  local AI_OPS = { ai_use = true, ai_add = true, ai_delete = true, ai_reset = true, ai_name = true,
    ai_base_url = true, ai_key = true, ai_model = true, models = true, test = true }
  if not AI_OPS[op] then
    return nil
  end
  local active, services, err = ensure_ai_services(window)
  if not services then
    return false, T('Not saved: ', '沒儲存：', '没保存：') .. tostring(err)
  end
  local cur = find_service(services, active) or services[1]
  if op ~= 'ai_delete' then
    wezterm.GLOBAL.ai_delete_armed = nil
  end
  local function save(what)
    local ok, e = write_ai_services(active, services)
    if not ok then
      return false, T('Not saved: ', '沒儲存：', '没保存：') .. tostring(e)
    end
    return true, what
  end
  -- 存好以後查一次模型列表，順便知道地址和 key 對不對
  local function save_and_check(what)
    local ok, text = save(what)
    if not ok then
      return ok, text
    end
    if cur.base_url == '' or cur.api_key == '' then
      local need = {}
      if cur.base_url == '' then table.insert(need, T('the address', '介面地址', '接口地址')) end
      if cur.api_key == '' then table.insert(need, T('the API key', 'API Key', 'API Key')) end
      return false, what .. string.format(T('. Still missing: %s', '；還要填上%s才能用', '；还要填上%s才能用'),
        table.concat(need, T(' and ', '和', '和'))), true
    end
    local models, e = fetch_ai_models(window, cur.name)
    if not models then
      return false, what .. T('. But it cannot be reached: ', '；但現在連不上：', '；但现在连不上：') .. tostring(e), true
    end
    local tail = ''
    if cur.model ~= '' and not ai_model_known(cur.name, cur.model) then
      return false, what .. string.format(T('. The connection works, but there is no model %s: pick another under “Models”', '；連線正常，但這家沒有模型 %s，點“選模型”換一個', '；连接正常，但这家没有模型 %s，点“选模型”换一个'),
        cur.model), true
    elseif cur.model == '' then
      tail = T('. Pick one under “Models”', '，點“選模型”挑一個', '，点“选模型”挑一个')
    end
    return true, what .. string.format(T('. The connection works, with %d models', '，連線正常，這家有 %d 個模型', '，连接正常，这家有 %d 个模型'), #models) .. tail
  end

  if op == 'ai_use' then
    local s = find_service(services, value)
    if not s then
      return false, string.format(T('There is no service named %s', '沒有叫 %s 的服務', '没有叫 %s 的服务'), value)
    end
    active, cur = s.name, s
    wezterm.GLOBAL.ai_models_open = nil
    if s.api_key ~= '' and s.base_url ~= '' and not wezterm.GLOBAL[ai_models_key(s.name)] then
      return save_and_check(T('Now using ', '已換成 ', '已换成 ') .. s.name)
    end
    return save(T('Now using ', '已換成 ', '已换成 ') .. s.name)
  elseif op == 'ai_add' then
    local new = T('New service', '新服務', '新服务')
    local name, n = new, 1
    while find_service(services, name) do
      n = n + 1
      name = new .. ' ' .. n
    end
    table.insert(services, { name = name, base_url = '', model = '', api_key = '' })
    active = name
    return save(string.format(T('Added “%s”. Fill in its name, address, API key and model', '加了一家“%s”，填上名稱、介面地址、API Key 和模型', '加了一家“%s”，填上名称、接口地址、API Key 和模型'), name))
  elseif op == 'ai_delete' then
    if not cur then
      return false, T('Nothing to delete', '沒有可刪的', '没有可删的')
    end
    if wezterm.GLOBAL.ai_delete_armed ~= cur.name then
      wezterm.GLOBAL.ai_delete_armed = cur.name
      return false, string.format(T('Click “Confirm” to delete %s and its API key', '再點一次“確認刪除”就刪掉 %s 和它的 API Key', '再点一次“确认删除”就删掉 %s 和它的 API Key'), cur.name)
    end
    wezterm.GLOBAL.ai_delete_armed = nil
    local _, i = find_service(services, cur.name)
    table.remove(services, i)
    set_ai_models(cur.name, nil)
    active = services[1] and services[1].name or ''
    return save(T('Deleted ', '已刪掉 ', '已删掉 ') .. cur.name .. (active ~= '' and (T('. Now using ', '，現在用 ', '，现在用 ') .. active) or ''))
  elseif op == 'ai_reset' then
    local added = {}
    for _, p in ipairs(AI_PRESETS) do
      if not find_service(services, p.name) then
        table.insert(services, copy_service(p))
        table.insert(added, p.name)
      end
    end
    return save(#added > 0 and (T('Added back ', '補回了 ', '补回了 ') .. table.concat(added, T(', ', '、', '、')))
      or T('Both services are there already', '出廠的兩家都在', '自带的两家都在'))
  elseif op == 'models' then
    if not cur then
      return false, T('Add a service first', '先新增一家服務', '先添加一家服务')
    end
    if wezterm.GLOBAL.ai_models_open == cur.name then
      wezterm.GLOBAL.ai_models_open = nil   -- 收起
      return true, nil
    end
    if cur.base_url == '' or cur.api_key == '' then
      return false, T('Enter the address and the API key first', '先填上介面地址和 API Key', '先填上接口地址和 API Key')
    end
    -- 每次展開都重新查一次，列表總是最新的
    local models, e = fetch_ai_models(window, cur.name)
    if not models then
      return false, T('Cannot get the list of models: ', '查不到模型列表：', '查不到模型列表：') .. tostring(e)
    end
    if #models == 0 then
      return true, T('This service lists no chat models. Type the name under “Model”', '這家介面沒有列出能對話的模型，直接在“模型”裡填名字', '这家接口没有列出能对话的模型，直接在“模型”里填名字')
    end
    wezterm.GLOBAL.ai_models_open = cur.name
    return true, string.format(T('%d chat models, the newest and strongest first. Click one to use it', '這家有 %d 個能對話的模型，新的、強的在上面；可以搜尋，點一下就換', '这家有 %d 个能对话的模型，新的、强的在上面；可以搜索，点一下就换'), #models)
  elseif op == 'test' then
    local r, e = ai_settings_call(window, nil, { 'test' })
    if not r then
      return false, T('The connection failed: ', '連線失敗：', '连接失败：') .. tostring(e)
    end
    if r.models and #r.models > 0 and cur then
      set_ai_models(cur.name, r)
    end
    if not r.model_ok then
      return false, string.format(T('Connected in %.1f s, but there is no model %s. Pick another one', '連線正常（%.1f 秒），但這家沒有模型 %s，請換一個', '连接正常（%.1f 秒），但这家没有模型 %s，请换一个'), r.ms / 1000, r.model)
    end
    return true, string.format(T('Connected in %.1f s. The API key (%s) works', '連線正常，用了 %.1f 秒，API Key（%s）能用', '连接正常，用了 %.1f 秒，API Key（%s）能用'), r.ms / 1000, r.key)
  end

  -- 下面改現在這家的一項
  if not cur then
    return false, T('Add a service first', '先新增一家服務', '先添加一家服务')
  end
  value = tostring(value or ''):gsub('^%s+', ''):gsub('%s+$', '')
  if op == 'ai_name' then
    if value == '' then
      return false, T('Enter a name', '名稱不能是空的', '名称不能是空的')
    end
    if value ~= cur.name and find_service(services, value) then
      return false, string.format(T('There is already a service named %s', '已經有一家叫 %s 了', '已经有一家叫 %s 了'), value)
    end
    if value ~= cur.name then
      local was_open = wezterm.GLOBAL.ai_models_open == cur.name
      rename_ai_models(cur.name, value)
      if was_open then
        wezterm.GLOBAL.ai_models_open = value
      end
    end
    cur.name, active = value, value
    return save(T('Renamed to ', '名稱已改成 ', '名称已改成 ') .. value)
  elseif op == 'ai_base_url' then
    local url = norm_base_url(value)
    if not url:match('^https?://[^%s/]+') or url:find('%s') then
      return false, T('The address must start with http:// or https://, such as https://api.openai.com/v1', '介面地址要以 http:// 或 https:// 開頭，例如 https://api.openai.com/v1', '接口地址要以 http:// 或 https:// 开头，例如 https://api.openai.com/v1')
    end
    cur.base_url = url
    set_ai_models(cur.name, nil)   -- 換了地址，上一個地址的模型列表不算數了
    return save_and_check(T('Address saved', '介面地址已儲存', '接口地址已保存'))
  elseif op == 'ai_key' then
    if not value:match('^[\33-\126]+$') or #value < 3 then
      return false, T('This doesn\'t look like an API key: letters, digits and symbols without spaces', '這不像 API Key：應該是一串沒有空格的英文字母、數字和符號', '这不像 API Key：应该是一串没有空格的英文字母、数字和符号')
    end
    cur.api_key = value
    return save_and_check(string.format(T('API key saved (%s)', 'API Key 已儲存（%s）', 'API Key 已保存（%s）'), key_tail(value)))
  elseif op == 'ai_model' then
    if not value:match('^%S+$') then
      return false, T('Enter the name of a model, without spaces', '模型名不能是空的，也不能有空格', '模型名不能是空的，也不能有空格')
    end
    cur.model = value
    local ok, text = save(T('Model: ', '模型已換成 ', '模型已换成 ') .. value)
    if ok then
      wezterm.GLOBAL.ai_models_open = nil   -- 選好了就收起列表
      if not ai_model_known(cur.name, value) then
        return false, text .. T('. It isn\'t in this service\'s list, check the name', '；但這家的模型列表裡沒有它，確認一下名字', '；但这家的模型列表里没有它，确认一下名字'), true
      end
    end
    return ok, text
  end
end

-- 最常用的幾個快捷鍵
local function settings_keys()
  local arrows = T('Arrow', '方向鍵', '方向键')
  local keys = IS_MAC and {
    { T('Sidebar', '側邊欄', '侧边栏'), 'Cmd+B' },
    { T('Settings', '設定', '设置'), 'Cmd+,' },
    { T('Commands', '命令面板', '命令面板'), 'Option+S' },
    { T('New tab', '新標籤', '新标签'), 'Cmd+T' },
    { T('Close tab', '關閉窗格或標籤', '关闭标签'), 'Cmd+W' },
    { T('Split', '分割窗格', '分屏'), 'Cmd+Option+Shift+' .. arrows },
    { T('Switch pane', '切換窗格', '切换窗格'), 'Cmd+Option+' .. arrows },
  } or {
    { T('Sidebar', '側邊欄', '侧边栏'), 'Ctrl+B' },
    { T('Settings', '設定', '设置'), 'Ctrl+Shift+,' },
    { T('Commands', '命令面板', '命令面板'), 'Alt+S' },
    { T('New tab', '新標籤', '新标签'), 'Ctrl+T' },
    { T('Close tab', '關閉窗格或標籤', '关闭标签'), 'Ctrl+Shift+W' },
    { T('Split', '分割窗格', '分屏'), 'Alt+Shift+' .. arrows },
    { T('Switch pane', '切換窗格', '切换窗格'), 'Alt+' .. arrows },
  }
  local options = {}
  for _, k in ipairs(keys) do
    table.insert(options, { label = k[1], value = k[2] })
  end
  return options
end

-- “終端字型”和“中文字型”兩行（只有 macOS）：平時只寫現在用的，點“更換”才重新掃描系統字型、
-- 展開可搜尋的列表（GLOBAL.fonts_open 記著展開的是哪一個：en 或 zh），選好就收起
function fonts.rows(prefs)
  local MAPLE_LABEL = T('Maple Mono (built-in)', 'Maple Mono（內建）', 'Maple Mono（内置）')
  local rows = {}
  local list, map = {}, {}
  local open = wezterm.GLOBAL.fonts_open
  if open or prefs.font_en ~= 'bundled' then
    list, map = fonts.list(false)
  end
  local chosen = fonts.chosen(prefs)
  local function name_of(info)
    return info.localized_name ~= '' and info.localized_name or info.family
  end
  local function add(label, which, op, value, now, options)
    local shown = open == which
    table.insert(rows, { kind = 'buttons', label = label, note = now, buttons = {
      { text = shown and T('Hide', '收起', '收起') or T('Change', '更換', '更换'), op = 'fonts', value = which } } })
    if shown then
      table.insert(rows, { kind = 'models', op = op, value = value, options = options,
        placeholder = string.format(T('Search %d fonts', '搜尋 %d 個字型', '搜索 %d 个字体'), #options) })
    end
  end

  -- 等寬的才列；自己裝的排在系統自帶的前面
  local options = { { label = MAPLE_LABEL, value = 'bundled' } }
  for _, own in ipairs { true, false } do
    for _, info in ipairs(list) do
      if info.monospace and info.user_installed == own then
        table.insert(options, { label = name_of(info), value = info.family })
      end
    end
  end
  add(T('Font', '終端字型', '终端字体'), 'en', 'font_en', chosen and chosen.family or 'bundled',
    chosen and name_of(chosen) or MAPLE_LABEL, options)

  -- Maple 和帶中文的等寬字型用自己的中文，這一行只給沒有中文的字型
  if chosen and not chosen.chinese then
    local auto = T('Automatic (PingFang)', '自動（蘋方）', '自动（苹方）')
    local zh = prefs.font_zh
    if zh ~= 'bundled' and not map[zh] then
      zh = 'auto'
    end
    options = { { label = auto, value = 'auto' }, { label = MAPLE_LABEL, value = 'bundled' } }
    for _, own in ipairs { true, false } do
      for _, info in ipairs(list) do
        if info.chinese and info.user_installed == own then
          table.insert(options, { label = name_of(info), value = info.family })
        end
      end
    end
    add(T('Chinese font', '中文字型', '中文字体'), 'zh', 'font_zh', zh,
      zh == 'auto' and auto or zh == 'bundled' and MAPLE_LABEL or name_of(map[zh]), options)
  end
  return rows
end

-- 更新（261217，261226 合成一條龍）：查新版、下載、校驗、安裝、請求重啟都由程式的一個執行緒做
-- （wezterm-gui/src/update.rs），這裡只顯示它做到哪一步，每到一步程式會讓設定頁重新讀一次。
-- 自動更新開著時它自己開始；關著時點“檢查更新”才開始，之後的步驟一樣。
-- 裝新版只換檔案，正在執行的不動；裝好了等窗格都空閒再重啟換上，視窗會恢復
local updates = {}

updates.rows = function(prefs)
  local st = wezterm.gui.update_status()
  local row = { kind = 'buttons', label = T('Version', '版本', '版本'), note = wezterm.version }
  local check = { text = T('Check for updates', '檢查更新', '检查更新'), op = 'update_check' }
  -- 自己用安裝包裝的新版，也算裝好了、等重啟
  local installed = st.phase == 'installed' and st.version or st.phase ~= 'installing' and session.new_version()
  if st.phase == 'checking' then
    row.note = T('Checking for updates…', '正在檢查更新…', '正在检查更新…')
  elseif st.phase == 'installing' then
    row.label = T('New version', '新版本', '新版本')
    row.note = string.format(T('Downloading and installing %s…', '正在下載安裝 %s…', '正在下载安装 %s…'), st.version)
  elseif installed then
    row.label = T('New version', '新版本', '新版本')
    row.note = string.format(session.waiting()
      and T('%s is installed, restarts when idle', '%s 已裝好，空閒時自動重啟', '%s 已装好，空闲时自动重启')
      or T('%s is installed, it runs after a restart', '%s 已裝好，重啟後換上', '%s 已装好，重启后换上'), installed)
    row.buttons = { { text = T('Restart now', '現在重啟', '现在重启'), op = 'restart', value = 'now',
      primary = #session.busy() == 0, danger = #session.busy() > 0 } }
    if st.url ~= '' then
      table.insert(row.buttons, { text = T('What\'s new', '更新說明', '更新说明'), op = 'update_notes', plain = true })
    end
  elseif st.phase == 'failed' then
    row.label = T('Not updated', '沒有更新成', '没有更新成')
    row.note = st.error
    row.buttons = { { text = T('Try again', '重試', '重试'), op = 'update_check' } }
  else
    if st.phase == 'latest' then
      row.note = row.note .. T(', the latest', '，已是最新', '，已是最新')
    elseif st.phase == 'unknown' then
      row.note = row.note .. T(', not one of the releases, so it is not updated from them',
        '，不是發佈頁上的版本，不會從那裡更新', '，不是发布页上的版本，不会从那里更新')
    end
    row.buttons = { check }
  end
  return { row, { kind = 'switch', label = T('Update automatically', '自動更新', '自动更新'), op = 'update_auto',
    value = prefs.auto_install and 'on' or 'off',
    options = { { label = T('Off', '關', '关'), value = 'off' }, { label = T('On', '開', '开'), value = 'on' } } } }
end

-- 設定頁的操作；不是更新的 op 回傳 nil
updates.op = function(op, value)
  if op == 'update_check' then
    wezterm.gui.update_start(true)
    return true, nil
  elseif op == 'update_notes' then
    wezterm.open_with(wezterm.gui.update_status().url)
    return true, nil
  elseif op == 'update_auto' then
    local on = value == 'on'
    local ok, e = save_pref('auto_install', on)
    if ok and on then
      wezterm.gui.update_start(false)
    end
    return ok, ok and (on and T('New versions install by themselves', '有新版本會自己裝好', '有新版本会自己装好')
      or T('New versions install when you click “Check for updates”', '點“檢查更新”才會更新', '点“检查更新”才会更新'))
      or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e))
  end
  return nil
end

local function settings_state(window)
  local sections = {}

  -- 用檔案裡現在的偏好，不用這份配置載入時的：剛改完、新配置還沒載入好時也顯示對的
  local prefs = read_prefs()
  local theme = THEMES[1]
  for _, t in ipairs(THEMES) do
    if t.id == prefs.theme then
      theme = t
    end
  end
  local dark = prefs.mode == 'dark' or (prefs.mode == 'system' and system_is_dark())
  local themes = {}
  for _, t in ipairs(THEMES) do
    local c = dark and t.dark or t.light
    table.insert(themes, { label = theme_name(t), value = t.id, colors = { c.bg, c.fg, c.acc, c.yel, c.blu } })
  end
  -- 字號讀配置檔案裡的那一行（剛改完、新配置還沒載入好時也對）；沒寫那一行時是配置裡實際的
  local size = file_font_size() or config.font_size or DEFAULT_FONT_SIZE
  local size_list = {}
  local listed = false
  for _, n in ipairs(FONT_SIZES) do
    table.insert(size_list, n)
    listed = listed or n == size
  end
  if not listed then
    -- 自己在檔案裡寫的字號（比如 13.5）不在列表裡：也列出來，好顯示成選中
    table.insert(size_list, size)
    table.sort(size_list)
  end
  local sizes = {}
  for _, n in ipairs(size_list) do
    table.insert(sizes, { label = string.format('%g', n), value = string.format('%g', n) })
  end
  local looks = {
    -- 語言的名字用它自己的文字寫，看不懂現在這種的人也找得到
    { kind = 'choice', label = T('Language', '語言', '语言'), op = 'language', value = prefs.language, options = {
        { label = 'English', value = 'en' },
        { label = '繁體中文', value = 'zh-TW' },
        { label = '简体中文', value = 'zh-CN' },
      } },
    { kind = 'choice', label = T('Mode', '模式', '模式'), op = 'mode', value = prefs.mode, options = {
        { label = T('System', '跟隨系統', '跟随系统'), value = 'system' },
        { label = T('Light', '淺色', '浅色'), value = 'light' },
        { label = T('Dark', '深色', '深色'), value = 'dark' },
      } },
    { kind = 'themes', label = T('Theme', '主題', '主题'), op = 'theme', value = theme.id, options = themes },
    { kind = 'step', label = T('Font size', '終端字級', '终端字号'), op = 'font_size', value = string.format('%g', size), options = sizes },
  }
  if IS_MAC then
    for i, row in ipairs(fonts.rows(prefs)) do
      table.insert(looks, 3 + i, row)   -- 主題下面、字級上面
    end
  end
  if not IS_MAC then
    -- 按這個視窗所在螢幕上的實際畫素調，一格是一個畫素
    local ok, d = pcall(function() return window:get_dimensions() end)
    local scale = ok and d and d.dpi and d.dpi / 96 or 1
    local bars = {}
    for px = math.ceil(34 * scale), math.floor(56 * scale) do
      table.insert(bars, { label = string.format('%d', px), value = string.format('%g', px / scale) })
    end
    -- 現在實際幾個畫素：存的數在別的縮放下可能不是整數，標籤欄高往上取整；一行字高比 64/3 小一點，是它的 0.9975 倍
    local px = math.ceil(prefs.bar_size * scale * 0.9975)
    table.insert(looks, { kind = 'step', label = T('Tab bar and icon strip size', '標籤欄高度和圖示列寬度', '标签栏高度和图标列宽度'), op = 'bar_size',
      value = string.format('%g', px / scale), options = bars })
  end
  if CAN_BLUR then
    local levels = {}
    local mine = prefs.transparency
    for n = 0, 80 do
      -- 自己在檔案裡寫的（比如 12.5）也列出來，好顯示成選中
      if mine > n - 1 and mine < n then
        table.insert(levels, { label = string.format('%g%%', mine), value = string.format('%g', mine) })
      end
      table.insert(levels, { label = n == 0 and T('Off', '關', '关') or n .. '%', value = string.format('%g', n) })
    end
    table.insert(looks, { kind = 'step', label = T('Transparency', '透明度', '透明度'), op = 'transparency',
      value = string.format('%g', mine), options = levels })
  end
  table.insert(looks, { kind = 'switch', label = T('Motion and pointer light', '動畫和指標光', '动画和指针光'), op = 'motion',
    value = prefs.motion and 'on' or 'off',
    options = { { label = T('Off', '關', '关'), value = 'off' }, { label = T('On', '開', '开'), value = 'on' } } })
  table.insert(looks, { kind = 'switch', label = T('Tabs on F1–F12', '標籤對應 F 鍵', '标签对应 F 键'), op = 'tab_keys',
    value = prefs.tab_keys and 'on' or 'off',
    options = { { label = T('Off', '關', '关'), value = 'off' }, { label = T('On', '開', '开'), value = 'on' } } })
  table.insert(looks, { kind = 'switch', label = T('Scroll bar', '捲軸', '滚动条'), op = 'scroll_bar',
    value = prefs.scroll_bar and 'on' or 'off',
    options = { { label = T('Off', '關', '关'), value = 'off' }, { label = T('On', '開', '开'), value = 'on' } } })
  local line_custom = prefs.tab_line_color_mode == 'custom'
  table.insert(looks, { kind = 'choice', label = T('Active tab and scroll bar color', '目前標籤和捲軸顏色', '当前标签和滚动条颜色'), op = 'tab_line_color_mode',
    value = line_custom and 'custom' or 'theme',
    options = { { label = T('Theme', '跟隨主題', '跟随主题'), value = 'theme' }, { label = T('Custom', '自訂', '自定义'), value = 'custom' } } })
  if line_custom then
    table.insert(looks, { kind = 'input', label = T('Color', '顏色', '颜色'), op = 'tab_line_color', value = prefs.tab_line_color,
      placeholder = T('#RRGGBB, Enter saves', '#RRGGBB，Enter 儲存', '#RRGGBB，Enter 保存') })
  end
  table.insert(sections, { title = T('Appearance', '外觀', '外观'), rows = looks })

  local ai = ai_settings_section(window)
  -- AI 一直放在最上面（261215）：以前填好了就挪到外觀下面，一儲存整欄就跳走
  table.insert(sections, 1, ai)
  local rows = {}
  local restart = { kind = 'buttons', label = T('Restart and restore windows', '重啟並恢復視窗', '重启并恢复窗口') }
  table.insert(rows, restart)
  if session.waiting() then
    restart.note = T('Restarts once all panes are idle', '等窗格都空閒了就重啟', '等窗格都空闲了就重启')
    restart.buttons = { { text = T('Cancel', '取消', '取消'), op = 'restart_cancel' } }
  else
    local busy = session.busy()
    if #busy == 0 then
      restart.buttons = { { text = T('Restart', '重啟', '重启'), op = 'restart', value = 'now' } }
    else
      restart.note = string.format(T('%d busy', '%d 個窗格在忙', '%d 个窗格在忙'), #busy)
      restart.buttons = {
        { text = T('When idle', '空閒時', '空闲时'), op = 'restart', value = 'wait' },
        { text = T('Now', '現在', '现在'), op = 'restart', value = 'now', danger = true },
      }
      local jumps = {}
      for _, b in ipairs(busy) do
        table.insert(jumps, { text = b.label, op = 'jump', value = tostring(b.pane_id), plain = true })
      end
      table.insert(rows, { kind = 'buttons', buttons = jumps })
    end
  end
  local _, previous = session.previous()
  if previous then
    table.insert(rows, { kind = 'buttons', label = T('Windows from last time', '上次的視窗', '上次的窗口'), note = previous,
      buttons = { { text = T('Restore', '恢復', '恢复'), op = 'restore' } } })
  end
  table.insert(sections, { title = T('Session', '會話', '会话'), rows = rows })
  table.insert(sections, { title = T('Updates', '更新', '更新'), rows = updates.rows(prefs) })

  local more = {}
  if IS_MAC then
    table.insert(more, {
      kind = 'buttons',
      label = T('Disk access', '磁碟取用權限', '磁盘访问权限'),
      note = T(
        'One-time setup so cd, Tab completion & sidebar avoid per-folder prompts',
        '一次授權後，cd、Tab 補全與側邊欄不再逐個目錄彈窗',
        '一次授权后，cd、Tab 补全与侧边栏不再逐个目录弹窗'
      ),
      buttons = {
        { text = T('Full Disk Access', '完整磁碟取用權', '完全磁盘访问'), op = 'open_privacy', value = 'all_files', primary = true },
        { text = T('Files & Folders', '檔案與資料夾', '文件与文件夹'), op = 'open_privacy', value = 'files' },
        { text = T('Reveal App', '定位程式', '定位应用'), op = 'open_privacy', value = 'reveal_app', plain = true },
      },
    })
  end
  table.insert(more, { kind = 'switch', label = T('Programs may set clipboard', '允許程式寫剪貼簿', '允许程序写剪贴板'), op = 'program_clipboard',
    value = prefs.program_clipboard and 'on' or 'off',
    options = { { label = T('Off', '關', '关'), value = 'off' }, { label = T('On', '開', '开'), value = 'on' } } })
  local file = wezterm.using_builtin_config
    and { kind = 'buttons', label = T('Your own configuration', '自己的設定檔', '自己的配置文件'), note = T('Only what you want to change', '寫上想改的幾行就行', '写上想改的几行就行'),
          buttons = { { text = T('Create', '建立', '新建'), op = 'make_config' } } }
    or wezterm.config_file
    and { kind = 'buttons', label = T('Configuration file', '設定檔', '配置文件'),
          note = (wezterm.config_file:gsub('\\', '/'):gsub('^' .. wezterm.home_dir:gsub('\\', '/'):gsub('%p', '%%%0'), '~')),
          buttons = { { text = T('Open', '開啟', '打开'), op = 'open_config' } } }
  if file then
    table.insert(more, file)
  end
  if #more > 0 then
    table.insert(sections, { title = T('More', '更多', '更多'), rows = more })
  end

  table.insert(sections, { title = T('Shortcuts', '快捷鍵', '快捷键'), rows = { { kind = 'keys', options = settings_keys() } } })
  return { sections = sections }
end

wezterm.on('sidebar-settings', function(window, pane, request)
  local okj, req = pcall(wezterm.json_parse, request or '')
  if not (okj and type(req) == 'table') then
    req = {}
  end
  local op, value = req.op or 'state', req.value or ''
  local msg, is_err, value_taken
  -- taken：填的值已經存下了（框裡清空），即使 ok 是 false，例如 key 存好了但還缺模型
  local function done(ok, text, taken)
    msg, is_err, value_taken = text, not ok, taken
  end
  local prefs = read_prefs()
  local ai_ok, ai_text, ai_taken = ai_settings_op(window, op, value)
  local up_ok, up_text = updates.op(op, value)
  if ai_ok ~= nil then
    done(ai_ok, ai_text, ai_taken)
  elseif up_ok ~= nil then
    done(up_ok, up_text)
  elseif op == 'theme' then
    if value ~= prefs.theme then
      local name = value
      for _, t in ipairs(THEMES) do
        if t.id == value then name = theme_name(t) end
      end
      local ok, e = save_pref('theme', value)
      done(ok, ok and (T('Theme: ', '已換成 ', '已换成 ') .. name) or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)))
    end
  elseif op == 'language' then
    if value ~= prefs.language then
      local ok, e = save_pref('language', value)
      done(ok, ok and T('Switched to English', '已換成繁體中文', '已换成简体中文')
        or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)))
    end
  elseif op == 'mode' then
    if value ~= prefs.mode then
      local ok, e = save_pref('mode', value)
      done(ok, ok and T('Changed', '已換好', '已换好') or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)))
    end
  elseif op == 'fonts' then
    if wezterm.GLOBAL.fonts_open == value then
      wezterm.GLOBAL.fonts_open = nil
    else
      fonts.list(true)   -- 重新掃描：剛裝的字型也在
      wezterm.GLOBAL.fonts_open = value
    end
  elseif op == 'font_en' or op == 'font_zh' then
    local _, map = fonts.list(false)
    if not (value == 'bundled' or map[value] or (op == 'font_zh' and value == 'auto')) then
      done(false, T('There is no such font: ', '系統裡找不到這個字型：', '系统里找不到这个字体：') .. value)
    elseif value ~= prefs[op] then
      wezterm.GLOBAL.fonts_open = nil   -- 選好了就收起列表
      local ok, e = save_pref(op, value)
      done(ok, ok and T('Changed', '已換好', '已换好') or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)))
    end
  elseif op == 'font_size' then
    local n = tonumber(value)
    if n and n >= 6 and n <= 72 and n ~= (file_font_size() or config.font_size) then
      local ok, e = save_font_size(n)
      done(ok, ok and string.format(T('Font size %s, saved in %s', '字號已換成 %s，寫進了 %s', '字号已换成 %s，写进了 %s'), value, CONFIG_FILE)
        or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)))
    end
  elseif op == 'transparency' then
    local n = tonumber(value)
    if n and n >= 0 and n <= 80 and n ~= prefs.transparency then
      -- 成功了不說話：看得見，而且提示會佔掉設定頁最下面那幾行的地方
      local ok, e = save_pref('transparency', n)
      if not ok then
        done(false, T('Not changed: ', '沒換成：', '没换成：') .. tostring(e))
      end
    end
  elseif op == 'bar_size' then
    local n = tonumber(value)
    if n and n >= 34 and n <= 56 and n ~= prefs.bar_size then
      local ok, e = save_pref('bar_size', n)
      if not ok then
        done(false, T('Not changed: ', '沒換成：', '没换成：') .. tostring(e))
      end
    end
  elseif op == 'motion' then
    local on = value == 'on'
    if on ~= prefs.motion then
      local ok, e = save_pref('motion', on)
      done(ok, ok and (on and T('Move the mouse along the tab bar to see it', '滑鼠沿著標籤欄移動就看得到', '鼠标沿着标签栏移动就看得到')
        or T('Nothing moves by itself any more', '已關閉動畫和指標光', '已关闭动画和指针光'))
        or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)))
    end
  elseif op == 'tab_keys' then
    local on = value == 'on'
    if on ~= prefs.tab_keys then
      local ok, e = save_pref('tab_keys', on)
      done(ok, ok and (on and T('Tabs are numbered F1–F12; Alt+F1… jumps to them', '標籤已對應 F1–F12，Alt+F1… 跳過去', '标签已对应 F1–F12，Alt+F1… 跳过去')
        or T('Tabs are no longer numbered F1–F12', '標籤不再對應 F 鍵', '标签不再对应 F 键'))
        or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)))
    end
  elseif op == 'scroll_bar' then
    local on = value == 'on'
    if on ~= prefs.scroll_bar then
      local ok, e = save_pref('scroll_bar', on)
      done(ok, ok and (on and T('Move the mouse to the right edge of the terminal to see it', '滑鼠移到終端右邊，捲軸就會出現', '鼠标移到终端右边，滚动条就会出现')
        or T('The scroll bar is off', '已關閉捲軸', '已关闭滚动条'))
        or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)))
    end
  elseif op == 'program_clipboard' then
    local on = value == 'on'
    if on ~= prefs.program_clipboard then
      local ok, e = save_pref('program_clipboard', on)
      done(ok, ok and (on and T('Programs can set the clipboard, also over SSH', '程式可以寫剪貼簿，SSH 裡的也可以', '程序可以写剪贴板，SSH 里的也可以')
        or T('Programs can\'t set the clipboard through the terminal, nor over SSH. Your own copying still works', '程式不能經終端寫剪貼簿，SSH 裡的也不行；自己劃選、按鍵複製照常', '程序不能经终端写剪贴板，SSH 里的也不行；自己划选、按键复制照常'))
        or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)))
    end
  elseif op == 'tab_line_color_mode' then
    if (value == 'theme' or value == 'custom') and value ~= prefs.tab_line_color_mode then
      local ok, e = save_pref('tab_line_color_mode', value)
      done(ok, ok and (value == 'custom'
          and (prefs.tab_line_color ~= '' and (T('Color: ', '顏色：', '颜色：') .. prefs.tab_line_color)
            or T('Enter a color below, such as #f2a65a', '在下面填一個顏色，例如 #f2a65a', '在下面填一个颜色，例如 #f2a65a'))
          or T('The color follows the theme', '顏色跟隨主題', '颜色跟随主题'))
        or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)))
    end
  elseif op == 'tab_line_color' then
    local color = tostring(value or ''):gsub('^%s+', ''):gsub('%s+$', '')
    if color == '' then
      done(false, T('Enter a color, such as #f2a65a', '填一個顏色，例如 #f2a65a', '填一个颜色，例如 #f2a65a'))
    elseif not pcall(wezterm.color.parse, color) then
      done(false, string.format(T('%s is not a color. Use #RRGGBB, such as #f2a65a', '%s 不是顏色，請填 #RRGGBB，例如 #f2a65a', '%s 不是颜色，请填 #RRGGBB，例如 #f2a65a'), color))
    elseif color ~= prefs.tab_line_color then
      local ok, e = save_pref('tab_line_color', color)
      done(ok, ok and (T('Color: ', '顏色：', '颜色：') .. color) or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)))
    end
  elseif op == 'make_config' then
    local path = wezterm.home_dir .. '/.wezterm.lua'
    local template = builtin_fn('user_config_template')()
    if file_exists(path) then
      done(false, path .. T(' exists already and was left as it is', ' 已經有了，沒動它', ' 已经有了，没动它'))
    elseif not template then
      done(false, T('This version can\'t create a configuration file for you', '這個版本的程式不能替你建配置檔案', '这个版本的程序不能替你建配置文件'))
    else
      local f = io.open(path, 'wb')
      if f then
        f:write(template)
        f:close()
        wezterm.reload_configuration()
        done(true, string.format(T('Created %s. Change it there; it applies when saved', '建好了：%s。在裡面改，儲存後自動生效', '建好了：%s。在里面改，保存后自动生效'), path))
      else
        done(false, T('Cannot write to ', '寫不進 ', '写不进 ') .. path)
      end
    end
  elseif op == 'open_config' then
    if wezterm.config_file then
      wezterm.open_with(wezterm.config_file)
    end
  elseif op == 'open_privacy' and IS_MAC then
    if value == 'all_files' then
      local ok, err = pcall(wezterm.background_child_process, {
        '/usr/bin/open',
        'x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles',
      })
      done(ok, ok and T(
        'Opened Full Disk Access. Enable WezTerm (use "Reveal App" to drag it in if needed), then choose "Quit & Reopen"',
        '已開啟「完整磁碟取用權」：開啟 WezTerm（若未列出可點「定位程式」拖入），接著點「結束並重新開啟」即生效',
        '已打开「完全磁盘访问权限」：开启 WezTerm（若未列出可点「定位应用」拖入），随后点「退出并重新打开」即生效'
      ) or tostring(err))
    elseif value == 'files' then
      local ok, err = pcall(wezterm.background_child_process, {
        '/usr/bin/open',
        'x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders',
      })
      done(ok, ok and T(
        'Opened Files & Folders. Enable the folders WezTerm should access',
        '已開啟「檔案與資料夾」：可在 WezTerm 下勾選允許取用的目錄',
        '已打开「文件与文件夹」：可在 WezTerm 下勾选允许访问的目录'
      ) or tostring(err))
    elseif value == 'reveal_app' then
      local dir = wezterm.executable_dir or ''
      local app = dir:match('^(.*%.app)/') or dir:match('^(.*%.app)$')
      if not app and file_exists('/Applications/WezTerm.app/Contents/Info.plist') then
        app = '/Applications/WezTerm.app'
      end
      local target = app or (dir ~= '' and dir or '/Applications/WezTerm.app')
      local ok, err = pcall(wezterm.background_child_process, { '/usr/bin/open', '-R', target })
      done(ok, ok and T(
        'Revealed WezTerm in Finder. Drag it into Full Disk Access if it is not listed',
        '已在 Finder 中顯示 WezTerm，若列表裡沒有可直接拖進「完整磁碟取用權」',
        '已在访达中显示 WezTerm，若列表里没有可直接拖进「完全磁盘访问权限」'
      ) or tostring(err))
    end
  elseif op == 'restart' then
    if value == 'wait' then
      session.start_waiting()
      done(true, T('WezTerm restarts once all panes are idle. You can cancel it here', '等窗格都空閒了自動重啟；這裡可以取消', '等窗格都空闲了自动重启；这里可以取消'))
    else
      session.restart_now(window)
      done(true, T('Restarting…', '正在重啟…', '正在重启…'))
    end
  elseif op == 'restart_cancel' then
    session.cancel_wait()
    done(true, T('The restart was cancelled', '不等了，不重啟', '不等了，不重启'))
  elseif op == 'restore' then
    session.restore_previous(window)
    done(true, T('The windows were restored', '已恢復上次的視窗', '已恢复上次的窗口'))
  elseif op == 'jump' then
    session.jump_to(tonumber(value))
  end
  local state = settings_state(window)
  -- 剛把 AI 服務寫進配置檔案時說一聲（第一次開啟設定）
  if not msg and wezterm.GLOBAL.ai_settings_note then
    msg, is_err = wezterm.GLOBAL.ai_settings_note, false
  end
  wezterm.GLOBAL.ai_settings_note = nil
  state.message = msg
  state.error = is_err or false
  state.taken = value_taken
  return wezterm.json_encode(state)
end)

-- 自動儲存掛在 update-status 上：它在視窗有動靜（有輸出、切換焦點、標題變了）之後觸發，
-- 最多每秒一次；距上次儲存滿 5 分鐘就存。視窗都安靜時不觸發，那時也沒有新東西要存
session.tick = function()
  local g = wezterm.GLOBAL
  local now = os.time()
  -- 從外面要求重啟（261129）：會話目錄裡出現 restart.request，就和設定選單裡選“等它們都空閒了自動重啟”
  -- 一樣（標籤欄右邊顯示 ⟳，設定選單裡可以取消）。給沒法按鍵的時候用，比如 Claude Code 裝完新版以後替你重啟：
  --   touch ~/.wezterm-session/restart.request
  -- 掛在 update-status 上，視窗有動靜時一兩秒內就會看到；檔案看到就刪，已經在等了就不再開一輪
  local request = SESSION_DIR .. '/restart.request'
  if read_text(request) then
    os.remove(request)
    if not g.restart_wait_since then
      start_waiting()
    end
  end
  if not g.session_saved_at then
    g.session_saved_at = now   -- 啟動後第一次儲存在 5 分鐘後
  elseif now - g.session_saved_at >= SAVE_EVERY then
    save_session('auto')
  end
end

wezterm.on('update-status', function(window, pane)
  session.tick(window, pane)
  -- 視窗在不在前臺，給標籤的“做完了你看過沒有”用（第 9 節）；焦點變化的事件之外這裡也記一下，
  -- 重新載入配置以後不用等下一次切換焦點
  wezterm.GLOBAL['focused_' .. tostring(window:window_id())] = window:is_focused()
end)

-- =================================================
-- 6. 快捷鍵 (Keybindings)
-- =================================================
-- 智慧關閉（SSH→DetachDomain，本地→CloseTab）：Windows 的 Ctrl+Shift+W / Ctrl+F4、macOS 的 Cmd+W 共用
local smart_close = wezterm.action_callback(function(window, pane)
  local domain = pane:get_domain_name()
  if domain ~= 'local' then
    window:perform_action(act.DetachDomain { DomainName = domain }, pane)
  else
    window:perform_action(act.CloseCurrentTab { confirm = false }, pane)
  end
end)

config.keys = {
  -- 字母鍵一律用 phys:（物理鍵位）：大寫鎖定時字母鍵產生的是 'S' 而不是 's'，
  -- 按字元匹配會失效；物理鍵位不受 Caps Lock 和輸入法影響（2026-10-21）

  -- -----------------------------------------------
  -- 【啟動器】
  -- -----------------------------------------------
  -- Alt + M / Option + M: 全功能啟動器（模糊搜尋 + SSH Domains + WSL）；
  -- 當前窗格在跑 agy（Google Antigravity CLI）時透傳 Alt+M（發送排隊對話），不攔截。
  -- 包在獨立閉包裡，不佔頂層 local 名額（Lua 主函式上限 200）
  {
    key = 'phys:M',
    mods = 'ALT',
    action = (function()
      local OPAQUE_HOST_PROCS = {
        ssh = true, mosh = true, ['mosh-client'] = true,
        tmux = true, zellij = true, screen = true,
        wsl = true, wslhost = true,
      }

      local function is_agy_proc_name(path)
        local base = proc_base(path)
        return base == 'agy' or base == 'antigravity' or base == 'antigravity-cli'
      end

      local function is_agy_proc_info(info)
        if not info then
          return false
        end
        return is_agy_proc_name(info.name)
          or is_agy_proc_name(info.executable)
          or is_agy_proc_name((info.argv or {})[1])
      end

      local function is_agy_user_vars(pane)
        local ok, vars = pcall(function() return pane:get_user_vars() end)
        if not ok or type(vars) ~= 'table' then
          return false
        end
        local app = (vars.program_app or ''):lower()
        if app ~= 'antigravity' and app ~= 'agy' then
          return false
        end
        local status = vars.program_status or ''
        return status ~= '' and vars.program_exited ~= '1'
      end

      local function is_agy_pane(pane)
        if not pane then
          return false
        end
        local ok_dom, domain = pcall(function() return pane:get_domain_name() end)
        if not ok_dom then
          return false
        end
        if domain ~= 'local' then
          return is_agy_user_vars(pane)
        end

        local chain = process_chain(pane)
        if #chain > 0 then
          local opaque = false
          for _, info in ipairs(chain) do
            if is_agy_proc_info(info) then
              return true
            end
            if OPAQUE_HOST_PROCS[proc_base(info.name)]
                or OPAQUE_HOST_PROCS[proc_base(info.executable)] then
              opaque = true
            end
          end
          if opaque then
            return is_agy_user_vars(pane)
          end
          return false
        end

        local ok_fg, fg_name = pcall(function() return pane:get_foreground_process_name() end)
        if ok_fg and fg_name and fg_name ~= '' then
          if is_agy_proc_name(fg_name) then
            return true
          end
          if OPAQUE_HOST_PROCS[proc_base(fg_name)] then
            return is_agy_user_vars(pane)
          end
          return false
        end

        return is_agy_user_vars(pane)
      end

      return wezterm.action_callback(function(window, pane)
        if is_agy_pane(pane) then
          window:perform_action(act.SendKey { key = 'm', mods = 'ALT' }, pane)
        else
          window:perform_action(
            act.ShowLauncherArgs {
              flags = 'FUZZY|LAUNCH_MENU_ITEMS|DOMAINS',
            },
            pane
          )
        end
      end)
    end)(),
  },

  -- Alt + S: 命令面板統一入口（搜命令庫 / 問 AI / 瀏覽分組），詳見 5.5 節
  { key = 'phys:S', mods = 'ALT', action = wezterm.action_callback(open_command_panel_action) },

  -- Ctrl + Shift + ,: 在右側側邊欄開啟設定（主題、AI、重啟），再按一次收起；和點側邊欄的齒輪一樣，詳見 5.6 節（261203）。
  -- 和 Windows Terminal 的 Ctrl+, 開啟設定同一個位置，按 261113 的規矩，WezTerm 自己的操作加 Shift
  { key = 'phys:Comma', mods = 'CTRL|SHIFT', action = wezterm.action_callback(function(window, pane)
    open_settings(window, pane)
  end) },

  -- -----------------------------------------------
  -- 【標籤操作】
  -- -----------------------------------------------
  -- 關閉標籤和常見終端（Windows Terminal、GNOME Terminal）一樣加 Shift（261113）：
  -- 不帶 Shift 的 Ctrl+W 交給程式，bash 和 Claude Code 裡是刪前一個詞。
  -- 新建標籤 261202 起改成 Ctrl+T（像瀏覽器），Ctrl+Shift+T 也照樣能用。
  -- 代價：bash 的 Ctrl+T（交換兩個字元）、Claude Code 的 Ctrl+T（顯示任務清單）收不到了。
  -- Ctrl + T / Ctrl + Shift + T: 新建標籤
  { key = 'phys:T', mods = 'CTRL', action = act.SpawnTab 'CurrentPaneDomain' },
  { key = 'phys:T', mods = 'CTRL|SHIFT', action = act.SpawnTab 'CurrentPaneDomain' },

  -- Ctrl + B: 顯示/隱藏右側側邊欄（261202，自編譯版的 ToggleFileSidebar，和標籤欄右上角的開關一樣）。
  -- 代價：bash 的 Ctrl+B（游標左移一格，方向鍵照樣能用）、Claude Code 的 Ctrl+B（把正在跑的命令轉到後臺）收不到了。
  -- 官方版沒有這個動作，換回官方版時刪掉這一行
  { key = 'phys:B', mods = 'CTRL', action = act.ToggleFileSidebar },

  -- Ctrl + Shift + W / Ctrl + F4: 智慧關閉（SSH→DetachDomain，本地→CloseTab）
  { key = 'phys:W', mods = 'CTRL|SHIFT', action = smart_close },
  { key = 'F4', mods = 'CTRL', action = smart_close },

  -- Ctrl + Q: 只關閉當前視窗（見上面的 close_current_window）
  { key = 'phys:Q', mods = 'CTRL', action = wezterm.action_callback(close_current_window) },

  -- 標籤順序切換，和 Firefox 一樣迴圈：最後一個再按 Ctrl+Tab 回到第一個（ActivateTabRelative 自帶迴圈）
  { key = 'Tab',   mods = 'CTRL',       action = act.ActivateTabRelative(1)  },
  { key = 'Tab',   mods = 'CTRL|SHIFT', action = act.ActivateTabRelative(-1) },

  -- -----------------------------------------------
  -- 【複製貼上】
  -- -----------------------------------------------
  { key = 'phys:C', mods = 'CTRL|SHIFT', action = act.CopyTo 'Clipboard' },
  { key = 'phys:V', mods = 'CTRL|SHIFT', action = act.PasteFrom 'Clipboard' },
  -- Ctrl+V 直接貼上（符合 Windows 習慣）
  -- 注意：bash 的 Ctrl+V「字面輸入下一個鍵」（quoted-insert）會被覆蓋，
  -- 如需該功能，請改用 Ctrl+Shift+V 之外的方式或臨時解綁
  { key = 'phys:V', mods = 'CTRL', action = act.PasteFrom 'Clipboard' },

  -- -----------------------------------------------
  -- 【窗格操作 / Pane】
  -- -----------------------------------------------
  -- Alt + 方向鍵：切換窗格
  { key = 'LeftArrow',  mods = 'ALT', action = act.ActivatePaneDirection 'Left'  },
  { key = 'RightArrow', mods = 'ALT', action = act.ActivatePaneDirection 'Right' },
  { key = 'UpArrow',    mods = 'ALT', action = act.ActivatePaneDirection 'Up'    },
  { key = 'DownArrow',  mods = 'ALT', action = act.ActivatePaneDirection 'Down'  },

  -- Alt + Shift + 方向鍵：向該方向分割新窗格（各佔 50%）
  { key = 'LeftArrow',  mods = 'ALT|SHIFT', action = act.SplitPane { direction = 'Left',  size = { Percent = 50 } } },
  { key = 'RightArrow', mods = 'ALT|SHIFT', action = act.SplitPane { direction = 'Right', size = { Percent = 50 } } },
  { key = 'UpArrow',    mods = 'ALT|SHIFT', action = act.SplitPane { direction = 'Up',    size = { Percent = 50 } } },
  { key = 'DownArrow',  mods = 'ALT|SHIFT', action = act.SplitPane { direction = 'Down',  size = { Percent = 50 } } },

  -- Alt + X: 關閉當前窗格
  { key = 'phys:X', mods = 'ALT', action = act.CloseCurrentPane { confirm = false } },

  -- -----------------------------------------------
  -- 【字型縮放】
  -- -----------------------------------------------
  { key = '=', mods = 'CTRL', action = act.IncreaseFontSize },
  { key = '-', mods = 'CTRL', action = act.DecreaseFontSize },
  { key = '0', mods = 'CTRL', action = act.ResetFontSize },

  -- -----------------------------------------------
  -- 【撤銷：Ctrl+_ 交給終端裡的程式】（261113）
  -- -----------------------------------------------
  -- Ctrl+_（美式鍵盤按 Ctrl+Shift+-）是命令列通用的撤銷鍵：bash/zsh（readline）、
  -- Claude Code 輸入框、Emacs 都認。WezTerm 預設把它綁成“縮小字型”，按了程式收不到。
  -- 這裡取消這幾條預設繫結，讓按鍵原樣傳給程式；縮小字型照舊用上面的 Ctrl+-。
  { key = '_', mods = 'CTRL',       action = act.DisableDefaultAssignment },
  { key = '_', mods = 'SHIFT|CTRL', action = act.DisableDefaultAssignment },
  { key = '-', mods = 'SHIFT|CTRL', action = act.DisableDefaultAssignment },

  -- 大寫鎖定時按 Ctrl+W，字元匹配得到的是 'W'，會命中 WezTerm 預設的“CTRL W 關閉標籤”。
  -- 取消這一條，大寫鎖定時也照樣傳給程式。Ctrl+T 261202 起就是新建標籤（物理鍵位，先匹配到上面），
  -- 不用再取消。Ctrl+Shift+W 先按物理鍵位匹配到上面【標籤操作】裡的繫結，不受影響。
  { key = 'W', mods = 'CTRL', action = act.DisableDefaultAssignment },
}

-- -----------------------------------------------
-- 【macOS：Cmd 系列】（261203）
-- -----------------------------------------------
-- 上面是按 Windows 習慣寫的 Ctrl 系列。macOS 上改用 Cmd，Ctrl 鍵原樣交給終端裡的程式
-- （zsh 的 Ctrl+B 左移、Ctrl+V 字面輸入、Ctrl+Q 暫存當前行，Claude Code 的 Ctrl+B、Ctrl+T 都能用了）：
--   Cmd+T 新建標籤   Cmd+W 智慧關閉標籤   Cmd+Shift+W 關閉當前視窗   Cmd+Q 退出（系統預設）
--   Cmd+B 側邊欄     Cmd+, 設定           Cmd+C / Cmd+V 複製貼上      Cmd+= / Cmd+- / Cmd+0 字號
--   Cmd+Option+方向鍵 切換窗格            Cmd+Option+Shift+方向鍵 分割窗格
--   （Option+方向鍵在 macOS 上是按詞移動，所以窗格操作加上 Cmd）
-- 其餘照舊：Option+S 命令面板、Option+M 啟動器、Option+X 關窗格、Ctrl+Tab 切換標籤，
-- 以及 WezTerm 自帶的 Cmd+1…9、Cmd+Shift+[ ]、Cmd+F 搜尋、Cmd+K 清屏。
if IS_MAC then
  local windows_only = {
    ['phys:T CTRL'] = true, ['phys:B CTRL'] = true, ['phys:Q CTRL'] = true, ['phys:V CTRL'] = true,
    ['phys:Comma CTRL|SHIFT'] = true,
    ['LeftArrow ALT'] = true, ['RightArrow ALT'] = true, ['UpArrow ALT'] = true, ['DownArrow ALT'] = true,
    ['LeftArrow ALT|SHIFT'] = true, ['RightArrow ALT|SHIFT'] = true,
    ['UpArrow ALT|SHIFT'] = true, ['DownArrow ALT|SHIFT'] = true,
  }
  local keys = {}
  for _, k in ipairs(config.keys) do
    if not windows_only[k.key .. ' ' .. (k.mods or '')] then
      table.insert(keys, k)
    end
  end
  local mac = {
    { key = 'phys:T', mods = 'SUPER', action = act.SpawnTab 'CurrentPaneDomain' },
    { key = 'phys:W', mods = 'SUPER', action = smart_close },
    { key = 'phys:W', mods = 'SUPER|SHIFT', action = wezterm.action_callback(close_current_window) },
    { key = 'phys:B', mods = 'SUPER', action = act.ToggleFileSidebar },
    { key = 'phys:Comma', mods = 'SUPER', action = wezterm.action_callback(function(window, pane)
      open_settings(window, pane)
    end) },
    { key = 'phys:C', mods = 'SUPER', action = act.CopyTo 'Clipboard' },
    { key = 'phys:V', mods = 'SUPER', action = act.PasteFrom 'Clipboard' },
    { key = '=', mods = 'SUPER', action = act.IncreaseFontSize },
    { key = '-', mods = 'SUPER', action = act.DecreaseFontSize },
    { key = '0', mods = 'SUPER', action = act.ResetFontSize },
  }
  for _, dir in ipairs { 'Left', 'Right', 'Up', 'Down' } do
    table.insert(mac, { key = dir .. 'Arrow', mods = 'SUPER|ALT', action = act.ActivatePaneDirection(dir) })
    table.insert(mac, { key = dir .. 'Arrow', mods = 'SUPER|ALT|SHIFT',
      action = act.SplitPane { direction = dir, size = { Percent = 50 } } })
  end
  for _, k in ipairs(mac) do
    table.insert(keys, k)
  end
  config.keys = keys
end

-- =================================================
-- 7. 滑鼠設定 (Mouse Bindings)
-- =================================================
-- 滾輪只滾動當前標籤的內容，不切換標籤（261109）。
-- 官方預設在標籤欄上滾滾輪會切換標籤；關掉後，自編譯版把標籤欄上的滾輪轉給下面的窗格，
-- 效果和在內容區滾一樣（官方版關掉後標籤欄上滾輪什麼都不做）。切換標籤用 Ctrl+Tab。
config.mouse_wheel_scrolls_tabs = false

config.mouse_bindings = {
  -- Right Click Paste (符合 Windows 習慣)
  {
    event = { Down = { streak = 1, button = 'Right' } },
    mods = 'NONE',
    action = act.PasteFrom 'Clipboard',
  },
  -- 選中即複製
  {
    event = { Up = { streak = 1, button = 'Left' } },
    mods = 'NONE',
    action = act.CompleteSelection 'Clipboard',
  },
  -- Cmd+點選（macOS）/ Ctrl+點選（Windows、Linux）開啟游標處的超連結；
  -- 同時覆蓋 mouse_reporting=true，確保在 agy / tmux / vim 等啟用滑鼠上報的 TUI 裡也能直接跳轉；
  -- Down 設為 Nop，避免按下事件洩漏給 TUI 而抬起事件被攔截造成狀態錯亂（不影響 Cmd+拖曳移動視窗）。
  {
    event = { Down = { streak = 1, button = 'Left' } },
    mods = IS_MAC and 'SUPER' or 'CTRL',
    action = act.Nop,
  },
  {
    event = { Up = { streak = 1, button = 'Left' } },
    mods = IS_MAC and 'SUPER' or 'CTRL',
    action = act.OpenLinkAtMouseCursor,
  },
  {
    event = { Down = { streak = 1, button = 'Left' } },
    mods = IS_MAC and 'SUPER' or 'CTRL',
    mouse_reporting = true,
    action = act.Nop,
  },
  {
    event = { Up = { streak = 1, button = 'Left' } },
    mods = IS_MAC and 'SUPER' or 'CTRL',
    mouse_reporting = true,
    action = act.OpenLinkAtMouseCursor,
  },
}

-- =================================================
-- 8. 視窗框架 (Window Frame)
-- =================================================
-- 標籤欄外觀仿 Firefox（261109）：標籤是浮在欄中間的圓角卡片，沒有分隔線；
-- 卡片形狀寫在自編譯版的 fancy_tab_bar.rs 裡，這裡只管字型和顏色；顏色跟著第 3 節選中的主題和深淺色（UI）。
-- 標籤欄和側邊欄用系統的界面字型（261215 起；以前和終端一樣用 Maple Mono NF CN）：
-- 等寬字型是給命令和程式碼的，界面上的字用系統自己的字型更緊湊、好讀，也和別的視窗一致。
-- 字號是界面的 12，終端的字號另外算（第 0 節），改終端字號時標籤欄不變。
-- 側邊欄的字是 11，見第 3 節 file_sidebar_font_size；側邊欄裡的命令仍用終端的等寬字型
local TAB_BAR_BG = UI.chrome
config.window_frame = {
  font_size = 12,
  font = wezterm.font_with_fallback {
    IS_MAC and 'Helvetica Neue' or 'Segoe UI',
    -- WezTerm 內建的圖示字型，必須排在中文字型前面：部分中文字型在私有區碼位上
    -- 有自訂字形，會把 Nerd Font 的終端圖示畫成別的符號
    'Symbols Nerd Font Mono',
    CJK_FONTS[1],   -- 中文標題與終端機使用同一套中文字型
    CJK_FONTS[2],
    -- Windows 自帶的單色符號字型，排最後，只補前面幾個都沒有的字元（261128）：標籤前面 Claude Code 的 ✳
    -- 前面三個都沒有，不補的話 WezTerm 拿自帶的彩色 emoji 字型畫成綠色，狀態顏色就看不出來了
    IS_MAC and 'Apple Symbols' or 'Segoe UI Symbol',
  },
  active_titlebar_bg = TAB_BAR_BG,
  inactive_titlebar_bg = TAB_BAR_BG,
  active_titlebar_fg = UI.fg,
  inactive_titlebar_fg = UI.fg2,
  -- 右上角最小化/最大化/關閉按鈕。官方版在 Windows 上不讀這幾項（只給 Linux 的 Wayland 標題欄用），
  -- 按鈕是純白線條、懸停半透明白底、關閉懸停純紅；自編譯版（261109）改成讀這裡，
  -- 懸停和「+」按鈕同一個顏色，關閉懸停用 Windows 11 的紅 #c42b1c（寫在原始碼裡）
  button_bg = TAB_BAR_BG,   -- 沒用到：按鈕平時透明，跟著標籤欄底色
  button_fg = UI.fg2,
  button_hover_bg = UI.raise,
  button_hover_fg = UI.fg,
}

-- 終端本身的顏色由 color_scheme 決定，colors 裡寫了的鍵會蓋過它。底色和分隔線在這裡寫一遍：
-- WezTerm 自帶的配色（GitHub Dark 這些）底色和面板差一點點，兩張卡片並排看得出來
config.colors = {
  background = UI.bg,
  split = UI.line,
  tab_bar = {
    background = TAB_BAR_BG,
    -- 當前標籤
    active_tab = { bg_color = UI.bg, fg_color = UI.fg },
    -- 其他標籤沒有底色，只是字暗一些，滑鼠移上去才顯出卡片
    inactive_tab = { bg_color = TAB_BAR_BG, fg_color = UI.fg2 },
    inactive_tab_hover = { bg_color = UI.raise, fg_color = UI.fg },
    -- 標籤之間的分隔豎線：自編譯版的卡片不畫它；設成底色是為了官方版裡也看不見
    inactive_tab_edge = TAB_BAR_BG,
    -- 「+」按鈕和齒輪按鈕（齒輪用同一組顏色，見 5.6 節）
    new_tab = { bg_color = TAB_BAR_BG, fg_color = UI.fg2 },
    new_tab_hover = { bg_color = UI.raise, fg_color = UI.fg },
  },
}


-- =================================================
-- 9. 標籤樣式 (Tab Format) - 智慧圖示 + 程序識別
-- =================================================
-- 按程序檔名精確查表（261103）。不能在完整路徑裡找子串：
-- C:\Program Files\Git\usr\bin\bash.exe 同時含 git、bash、sh，pairs 順序又不固定，圖示會隨機出錯
-- 圖示用 wezterm.nerdfonts 的名字引用（261109）：以前直接寫圖示字元，編輯時被替換成了空格，
-- 大部分標籤前面只剩一個空白。WezTerm 自帶 Nerd Font 符號字型，不用另裝
local nf = wezterm.nerdfonts
local PROCESS_ICONS = {
  claude     = '✦',
  nvim       = nf.custom_neovim,
  vim        = nf.custom_vim,
  ssh        = nf.cod_remote,
  git        = nf.dev_git,
  pwsh       = nf.md_powershell,
  powershell = nf.md_powershell,
  python     = nf.dev_python,
  node       = nf.dev_nodejs_small,
  npm        = nf.dev_npm,
  cargo      = nf.dev_rust,
  rust       = nf.dev_rust,
  wsl        = nf.dev_linux,
  bash       = nf.cod_terminal,
  sh         = nf.cod_terminal,
}

PROCESS_ICONS.rustc = PROCESS_ICONS.rust
PROCESS_ICONS['rust-analyzer'] = PROCESS_ICONS.rust
PROCESS_ICONS.python3 = PROCESS_ICONS.python
-- agy（Google Antigravity CLI）：和第 9 節狀態圖示用的同一個字元
PROCESS_ICONS.agy = 'Λ'
PROCESS_ICONS.antigravity = 'Λ'

-- 標題開頭是不是程式自己放的狀態圖示：一個非 ASCII、非中日韓文字的字元，後面跟空格。
-- Claude Code 是 ✳（空閒）和 ◐◓◑◒、⠂⠐ 之類（幹活中），pi 是 π；有它就不再加程序圖示
local function has_status_icon(title)
  if not title:match('^[\xC2-\xF4][\x80-\xBF]* ') then
    return false
  end
  local ok, cp = pcall(utf8.codepoint, title, 1)
  if not ok then
    return false
  end
  local cjk = (cp >= 0x2E80 and cp <= 0x9FFF) or (cp >= 0xAC00 and cp <= 0xD7AF)
    or (cp >= 0xF900 and cp <= 0xFAFF) or (cp >= 0xFF00 and cp <= 0xFFEF)
  return not cjk
end

-- 標題最多顯示多少列（中文算 2 列），超出的截掉並加 …，和瀏覽器標籤一樣寬度有上限。
-- 標籤欄放不下時，自編譯版先從最寬的標籤裁起，短標題不動，裁過的同樣以 … 結尾、不壓住 ×
local TAB_TITLE_MAX_COLS = 28
local function fit_title(s)
  if wezterm.column_width(s) <= TAB_TITLE_MAX_COLS then
    return s
  end
  return wezterm.truncate_right(s, TAB_TITLE_MAX_COLS - 1) .. '…'
end

-- 資料夾名，去掉開頭的日期（例如 260101_xxx），主目錄寫成 ~
local HOME_DIR = wezterm.home_dir:gsub('\\', '/'):lower()
local function folder_label(path)
  path = path:gsub('\\', '/'):gsub('^/(%a:)', '%1'):gsub('/+$', '')
  if path:lower() == HOME_DIR then
    return '~'
  end
  local name = path:match('([^/]+)$') or path
  local short = name:gsub('^%d%d%d%d%d%d[_ ]+', '')
  return short ~= '' and short or name
end

-- 窗格的當前目錄來自 ~/.bashrc 裡的 OSC 7；還沒上報過就是 nil
local function pane_folder(pane)
  local cwd = pane.current_working_dir
  if type(cwd) ~= 'userdata' or not cwd.file_path or cwd.file_path == '' then
    return nil
  end
  return folder_label(cwd.file_path)
end

-- 程式自己沒設標題時，WezTerm 拿程序檔名當標題（bash.exe），幾個標籤都一樣，分不出誰是誰。
-- 這時改顯示當前資料夾名（261109）；Git Bash 預設提示符設的「MINGW64:/d/xxx」也算
local function is_shell_title(title)
  return (SHELL_PROCS[proc_base(title)] and not title:find(' ', 1, true))
    or title:match('^MINGW%d%d:') or title:match('^MSYS2?:')
    or title:match('^UCRT64:') or title:match('^CLANG%w+:') or title:match('^CYGWIN:')
end

-- pi 的標題是「π - 會話名 - 資料夾名」，沒起會話名時是「π - 資料夾名」（見 pi 原始碼
-- interactive-mode.js 的 setTitle）。去掉橫線：有會話名只留會話名，沒有就留去掉日期的資料夾名
local function pi_title(title)
  local rest = title:match('^π %- (.+)$')
  if not rest then
    return nil
  end
  local session = rest:match('^(.+) %- [^/\\]-$')
  return 'π ' .. (session or folder_label(rest))
end

local function display_title(tab, pane)
  if tab.tab_title ~= '' then
    return tab.tab_title   -- 自己改過名的標籤原樣顯示
  end
  local title = pane.title
  if is_shell_title(title) then
    return pane_folder(pane) or title
  end
  return pi_title(title) or title
end

-- 程式自己報的狀態（OSC 7501，261128；261215 補上 Codex、agy）
-- 程式啟動時問終端認不認識 OSC 7501，自編譯版回答“認識”以後，它們把自己的狀態報上來，
-- WezTerm 記在窗格的使用者變數裡：
--   program_status  idle 空閒、working 在幹活、blocked 等你、done 做完了、error 出錯；空字串是已清除
--   program_app     claude-code、codex、antigravity（agy）、pi……
--   program_kind    等你什麼：permission 批准、question 回答、auth 登入
--   program_msg     一句說明，比如 trust this folder
--   program_exited  1：程式已經回到 shell、只留下做完了或出錯（自編譯版每秒看一次 shell 底下還有沒有程式）
-- 261215 實測：Claude Code 2.1.347、pi 1.10、agy 1.5.31 先探測再報；Codex 0.177 不探測、直接報。
-- agy 退出時只報 idle、不清除，所以自編譯版看到 shell 回到提示符，就把空閒、幹活、等你的記錄丟掉。
-- 標籤前面的圖示照方案一（Y3S 專案 docs/design/終端狀態圖示-5種方案.html）：每個程式用自己的字元，
-- 顏色和動畫表示狀態。官方版、舊的自編譯版不回答探測，這些變數一直是空的，照原來的方式顯示
-- （Claude Code 自己在標題前放 ✳、◐◑）。探測被回答以後，Claude Code 就不再往標題裡放這些了。
-- 舊版 Codex（0.158 那時）不報 7501，只認它標題裡閃的「[ ! ] Action Required」，算等你批准
-- sets_title：程式自己設標題（下面用來判斷它是不是崩了）。agy 不設，標題是它啟動的 MCP 伺服器設的
-- （npm、cmd.exe、chrome-devtools-mcp），所以 agy 的標籤顯示資料夾名
local STATUS_APPS = {
  -- Claude Code 輸入框上方那個轉圈，來回放。✳ 有彩色 emoji 的寫法：不加 U+FE0E（要文字樣式），
  -- WezTerm 會拿 emoji 字型把它畫成綠色，不管設的什麼顏色
  ['claude-code'] = { glyph = '✳\u{FE0E}', color = IS_DARK and '#d97757' or '#c85a32', sets_title = true,
                      frames = { '·', '✢', '✳\u{FE0E}', '✶', '✻', '✽', '✻', '✶', '✳\u{FE0E}', '✢' } },
  pi = { glyph = 'π', color = IS_DARK and '#a497ff' or '#6b5ce7', sets_title = true,
         frames = { '⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏' } },
  codex = { glyph = '❯', color = IS_DARK and '#e6e6ea' or '#3a3a3c', sets_title = true },
  -- agy（Google Antigravity CLI）的 logo 是一道拱，用 Λ、Google 藍；轉圈用它自己狀態列上的 8 點盲文
  antigravity = { glyph = 'Λ', color = IS_DARK and '#5b9cff' or '#1a73e8', sets_title = false, label = 'agy',
                  frames = { '⣾', '⣽', '⣻', '⢿', '⡿', '⣟', '⣯', '⣷' } },
}
STATUS_APPS.agy = STATUS_APPS.antigravity
local STATUS_OTHER = { glyph = '●', color = IS_DARK and '#a9b1d6' or '#5f6678' }   -- 別的程式報的 7501
local STATUS_COLOR = IS_DARK
  and { blocked = '#ff9f0a', blocked_dim = '#8a5a17', done = '#30d158', error = '#ff453a' }
  or { blocked = '#e07b00', blocked_dim = '#f2c98a', done = '#1f9d48', error = '#d70015' }
-- 轉圈每一幀多少毫秒。自編譯版在有標籤幹活、等你的時候，每 120 毫秒重畫一次標籤欄
local STATUS_FRAME_MS = 120
local STATUS_BLINK_MS = 700   -- 等你時一明一暗
-- ! ? ✕ 放在哪：false 緊跟圖示（標籤欄擠的時候標籤從末尾裁，放在名字後面會被裁掉）；
-- true 放在名字後面（方案頁上的樣子）
local STATUS_MARK_AFTER_TITLE = false

local function now_ms()
  return tonumber(wezterm.time.now():format('%s%3f')) or 0
end

-- 做完了的標籤，視窗在前臺時你切到它看過一次，就當空閒：“做完了”只提醒沒看過的（和 herdr 一樣）。
-- 看沒看過記在 GLOBAL 裡，重新載入配置也還在；狀態一變就重新算
local function seen_key(pane_id)
  return 'status_seen_' .. tostring(pane_id)
end

wezterm.on('user-var-changed', function(window, pane, name, value)
  if name == 'program_status' then
    wezterm.GLOBAL[seen_key(pane:pane_id())] = false
  end
end)

-- 哪個視窗在前臺。format-tab-title 裡不能調 gui_window_for_mux_window（它是非同步的，會報
-- attempt to yield from outside a coroutine），所以在焦點變化時記下來
wezterm.on('window-focus-changed', function(window, pane)
  wezterm.GLOBAL['focused_' .. tostring(window:window_id())] = window:is_focused()
end)

-- 報狀態時沒帶 app（規範裡 app 可以不寫，子記錄也可能先到）：按前臺程序、標題猜是誰
local function guess_status_app(pane)
  if pane.domain_name == 'local' then
    local p = proc_base(pane.foreground_process_name)
    if p == 'claude' or p == 'codex' or p == 'agy' or p == 'antigravity' then
      return p == 'claude' and 'claude-code' or p == 'agy' and 'antigravity' or p
    end
  end
  local title = pane.title or ''
  if title:lower():find('claude', 1, true) then
    return 'claude-code'
  elseif title:match('^π ') then
    return 'pi'
  end
  return ''
end

-- 窗格現在報的狀態；沒報過 7501 的返回 nil
local function program_status(tab, pane)
  local vars = pane.user_vars or {}
  local state = vars.program_status
  if not state or state == '' then
    return nil
  end
  local app = vars.program_app or ''
  if app == '' then
    app = guess_status_app(pane)
  end
  -- 程式崩了、沒來得及清除：自編譯版每秒看一次 shell 回沒回到提示符（見上面 program_exited），
  -- 這裡再看一眼標題，馬上就能反應，SSH 這類看不到程序的窗格也管用：自己設標題的程式，標題已經變回
  -- shell 的（bash.exe、MINGW64:/d/…）就不再算。不看前臺程序：Claude Code 跑 hook、Bash 工具時
  -- 前臺程序就是 bash，它其實還在。agy 不設標題，不能這樣看
  local info = STATUS_APPS[app]
  if state ~= 'done' and state ~= 'error' and info and info.sets_title
      and is_shell_title(pane.title or '') then
    return nil
  end
  if state == 'done' or state == 'error' then
    local key = seen_key(pane.pane_id)
    if not wezterm.GLOBAL[key] and tab.is_active
        and wezterm.GLOBAL['focused_' .. tostring(tab.window_id)] then
      wezterm.GLOBAL[key] = true
    end
    if wezterm.GLOBAL[key] then
      -- 看過了：程式已經退出的，圖示不再留著；還在的，做完了當空閒，出錯照舊紅色
      if vars.program_exited == '1' then
        return nil
      elseif state == 'done' then
        state = 'idle'
      end
    end
  end
  return { state = state, app = app, kind = vars.program_kind or '' }
end

-- 舊版 Codex 不報 7501：標題是「[ ! ] Action Required」（和「[ . ]」來回閃）時是等你批准，別的時候只顯示它的字元。
-- 新版（0.177）報了 7501 就走上面那條，用不到這裡
local function codex_status(pane)
  local title = pane.title or ''
  if title:match('^%[ [!.] %] Action Required') then
    return { state = 'blocked', app = 'codex', kind = 'permission' }
  end
  if pane.domain_name == 'local' and proc_base(pane.foreground_process_name) == 'codex' then
    return { state = 'plain', app = 'codex' }
  end
end

-- 圖示的字元和顏色，名字後面要不要加 ! ? ✕
local function status_icon(st)
  local app = STATUS_APPS[st.app] or STATUS_OTHER
  local glyph, color, mark, mark_color = app.glyph, app.color, nil, nil
  local blink_on = (now_ms() // STATUS_BLINK_MS) % 2 == 0
  if st.state == 'working' then
    if app.frames then
      glyph = app.frames[(now_ms() // STATUS_FRAME_MS) % #app.frames + 1]
    elseif not blink_on then
      color = UI.fg3
    end
  elseif st.state == 'blocked' then
    color = blink_on and STATUS_COLOR.blocked or STATUS_COLOR.blocked_dim
    mark, mark_color = (st.kind == 'question') and '?' or '!', STATUS_COLOR.blocked
  elseif st.state == 'done' then
    color = STATUS_COLOR.done
  elseif st.state == 'error' then
    color, mark, mark_color = STATUS_COLOR.error, '✕', STATUS_COLOR.error
  elseif st.state == 'idle' then
    color = UI.fg3
  end
  return glyph, color, mark, mark_color
end

local function status_tab_title(tab, pane_obj, st, hover)
  local title = display_title(tab, pane_obj)
  local info = STATUS_APPS[st.app]
  if tab.tab_title == '' and info and info.sets_title == false then
    -- agy 不設標題，pane.title 是它啟動的 MCP 伺服器設的，改顯示資料夾名
    title = pane_folder(pane_obj) or info.label or st.app
  elseif st.app == 'codex' then
    title = (title:gsub('^%[ [!.] %] Action Required ?|? ?', ''))
  elseif has_status_icon(title) then
    title = (title:gsub('^[^ ]+ ', '', 1))   -- 圖示自己畫，去掉標題里程式放的（pi 的 π）
  end
  if title == '' then
    title = pane_obj.title
  end
  local glyph, color, mark, mark_color = status_icon(st)
  -- 名字用標籤自己的字色。fancy 標籤欄裡 ResetAttributes 回不到它，要明寫
  local ui = UI
  local title_fg = (tab.is_active or hover) and ui.fg or ui.fg2
  local items = { { Foreground = { Color = color } }, { Text = glyph } }
  if mark and not STATUS_MARK_AFTER_TITLE then
    table.insert(items, { Foreground = { Color = mark_color } })
    table.insert(items, { Text = mark })
  end
  table.insert(items, { Foreground = { Color = title_fg } })
  table.insert(items, { Text = ' ' .. fit_title(title) })
  if mark and STATUS_MARK_AFTER_TITLE then
    table.insert(items, { Foreground = { Color = mark_color } })
    table.insert(items, { Text = ' ' .. mark })
  end
  return items
end

-- 標籤對應鍵盤 F1–F12（261218）
-- 設定頁“標籤對應 F 鍵”打開以後（偏好 tab_keys，出廠關；Ctrl+Alt+K 也能開關）：
-- * 標籤按標籤欄裡的位置編號：第一個視窗的第 1 個標籤是 F1，往後依次；多個視窗按開啟的先後接著編，
--   只算目前工作區的視窗，最多 12 個。關掉一個標籤，後面的往前補；拖動標籤，編號跟著位置走。
--   標籤名前面顯示 F1、F2……
-- * Alt+F1…F12 跳到那個標籤（在別的視窗就把那個視窗切到前臺）。Windows 上 Alt+F4 平時是關視窗，打開這個功能後
--   它也是跳到 F4，不關視窗（按錯了只是換標籤，不會整個視窗沒了）。綁的是物理鍵 phys:F4：Alt+F4 關視窗是
--   window.rs 裡寫死的特例，普通綁定在它後面、攔不住，物理鍵綁定在它前面。
-- * 每個標籤的 OSC 7501 狀態寫進 <狀態目錄>/wezterm.json，給鍵盤這類外部程式讀；哪個鍵亮什麼顏色由它們
--   自己決定，WezTerm 不管是什麼鍵盤。狀態和標籤圖示用同一套判斷（program_status），一個標籤取它
--   最要緊的窗格：blocked 等你 > error 出錯 > working 幹活 > done 做完了 > idle 空閒，都沒有是 none。
--   狀態目錄：Windows 是 %LOCALAPPDATA%\agent-status，其他系統是 $XDG_STATE_HOME/agent-status
--   （沒設就是 ~/.local/state/agent-status）；測試時用 WEZTERM_AGENT_STATUS_DIR 換掉。別的終端、程式也可以往這個目錄寫自己的 *.json，格式相同。
--   格式：{"source":"wezterm","enabled":true,"time":<秒>,"slots":{"1":{"state":"working",
--   "app":"claude-code","kind":"","tab_id":12,"title":"…","active":true}}}（active：是它視窗裡目前的標籤）
--   有變化就寫，沒變化每 5 秒寫一次（time 當心跳：讀的一方超過 15 秒沒更新就當 WezTerm 關了）。
--   關掉這個功能時寫一次 enabled=false、slots 為空，讀的一方馬上就知道；從來沒打開過就什麼都不寫。
-- 主函式的區域變數快到 Lua 的上限（200 個）了，這一節的東西都掛在 K 上、包在 do … end 裡
do
local K = { on = PREFS.tab_keys, max = 12 }
-- WEZTERM_AGENT_STATUS_DIR 給測試換目錄（和 WEZTERM_THEME_FILE 一樣），不動真的狀態檔案
K.dir = os.getenv('WEZTERM_AGENT_STATUS_DIR') or (IS_WIN
  and ((os.getenv('LOCALAPPDATA') or (wezterm.home_dir .. '/AppData/Local')):gsub('\\', '/') .. '/agent-status')
  or ((os.getenv('XDG_STATE_HOME') or (wezterm.home_dir .. '/.local/state')) .. '/agent-status'))
K.file = K.dir .. '/wezterm.json'
K.rank = { blocked = 5, error = 4, working = 3, done = 2, idle = 1 }

-- 目前工作區所有視窗的標籤，按視窗先後、標籤位置排好
function K.tabs_in_order()
  local ws = wezterm.mux.get_active_workspace()
  local wins = {}
  for _, mw in ipairs(wezterm.mux.all_windows()) do
    if mw:get_workspace() == ws then
      table.insert(wins, mw)
    end
  end
  table.sort(wins, function(a, b) return a:window_id() < b:window_id() end)
  local out = {}
  for _, mw in ipairs(wins) do
    for _, ti in ipairs(mw:tabs_with_info()) do
      table.insert(out, { tab = ti.tab, window = mw, active = ti.is_active })
    end
  end
  return out
end

-- program_status 要的是 format-tab-title 那種窗格資訊表，這裡用 mux 的窗格物件拼一個；
-- 前臺程序名查起來慢，用到才查
function K.pane_info(p)
  local info = { pane_id = p:pane_id(), title = p:get_title(), user_vars = p:get_user_vars(),
                 domain_name = p:get_domain_name() }
  return setmetatable(info, { __index = function(t, k)
    if k == 'foreground_process_name' then
      local ok, v = pcall(function() return p:get_foreground_process_name() end)
      rawset(t, k, ok and v or '')
      return rawget(t, k)
    end
  end })
end

-- 標籤欄裡第幾個：前面視窗的標籤數 + 這個視窗裡的位置。前面視窗有幾個標籤記在 GLOBAL 裡（每秒更新），
-- 只有一個視窗時用不到它，關掉標籤馬上重新編號
K.offsets_src, K.offsets = nil, {}
function K.tab_key_number(tab)
  local src = wezterm.GLOBAL.tab_keys_offsets
  if src ~= K.offsets_src then
    local ok, v = pcall(wezterm.json_parse, src or '{}')
    K.offsets_src, K.offsets = src, (ok and type(v) == 'table') and v or {}
  end
  local n = (K.offsets[tostring(tab.window_id)] or 0) + tab.tab_index + 1
  return n <= K.max and n or nil
end

function K.with_tab_key(tab, hover, result)
  if not K.on then
    return result
  end
  local n = K.tab_key_number(tab)
  if not n then
    return result
  end
  local items = { { Foreground = { Color = tab.is_active and UI.fg2 or UI.fg3 } }, { Text = 'F' .. n .. ' ' } }
  if type(result) == 'string' then
    -- 名字用標籤自己的字色。fancy 標籤欄裡 ResetAttributes 回不到它，要明寫
    table.insert(items, { Foreground = { Color = (tab.is_active or hover) and UI.fg or UI.fg2 } })
    table.insert(items, { Text = result })
  else
    for _, it in ipairs(result) do
      table.insert(items, it)
    end
  end
  return items
end

function K.tab_keys_export()
  local g = wezterm.GLOBAL
  local slots, offs = {}, {}
  if K.on then
    for n, e in ipairs(K.tabs_in_order()) do
      local wid = tostring(e.window:window_id())
      if offs[wid] == nil then
        offs[wid] = n - 1
      end
      if n <= K.max then
        local tabinfo = { is_active = e.active, window_id = e.window:window_id() }
        local best, best_rank = nil, 0
        for _, p in ipairs(e.tab:panes()) do
          local ok, st = pcall(program_status, tabinfo, K.pane_info(p))
          local r = ok and st and K.rank[st.state] or 0
          if r > best_rank then
            best, best_rank = st, r
          end
        end
        local title = ''
        pcall(function() title = e.tab:get_title() end)
        if title == '' then
          pcall(function() title = e.tab:active_pane():get_title() end)
        end
        slots[tostring(n)] = { state = best and best.state or 'none', app = best and best.app or '',
                               kind = best and best.kind or '', tab_id = e.tab:tab_id(), title = title,
                               active = e.active }
      end
    end
  end
  g.tab_keys_offsets = wezterm.json_encode(offs)
  local key = wezterm.json_encode({ on = K.on, slots = slots })
  local now = os.time()
  if key == g.tab_keys_last and (not K.on or now - (g.tab_keys_written or 0) < 5) then
    return
  end
  if not K.on and not file_exists(K.file) then
    g.tab_keys_last = key   -- 從來沒打開過：不建目錄、不寫檔案
    return
  end
  if not g.agent_status_dir_ok then
    g.agent_status_dir_ok = ensure_dir(K.dir)
  end
  -- slots 空的時候 json_encode 會寫成 []，所以自己拼：讀的一方一律當物件讀
  local body = string.format('{"source":"wezterm","enabled":%s,"time":%d,"slots":%s}',
    tostring(K.on and true or false), now, next(slots) and wezterm.json_encode(slots) or '{}')
  if write_text(K.file, body) then
    g.tab_keys_last, g.tab_keys_written = key, now
  end
end

wezterm.on('update-status', function(window, pane)
  local ok, err = pcall(K.tab_keys_export)
  if not ok then
    wezterm.log_warn('tab keys: ' .. tostring(err))
  end
end)

function K.jump_to_tab_key(n)
  return wezterm.action_callback(function(window, pane)
    local e = K.tabs_in_order()[n]
    if not e then
      return
    end
    e.tab:activate()
    if e.window:window_id() ~= window:window_id() then
      local gw = e.window:gui_window()
      if gw then
        gw:focus()
      end
    end
  end)
end

function K.toggle_tab_keys(window)
  local on = not read_prefs().tab_keys
  local ok, e = save_pref('tab_keys', on)
  window:toast_notification('WezTerm', ok and (on
      and T('Tabs are numbered F1–F12; Alt+F1… jumps to them', '標籤已對應 F1–F12，Alt+F1… 跳過去', '标签已对应 F1–F12，Alt+F1… 跳过去')
      or T('Tabs are no longer numbered F1–F12', '標籤不再對應 F 鍵', '标签不再对应 F 键'))
    or (T('Not changed: ', '沒換成：', '没换成：') .. tostring(e)), nil, 4000)
end

-- 在函式裡加：最外層的 for 也要佔區域變數的位置
function K.add_keys()
  table.insert(config.keys, { key = 'k', mods = 'CTRL|ALT', action = wezterm.action_callback(function(window, pane)
    K.toggle_tab_keys(window)
  end) })
  if K.on then
    for n = 1, K.max do
      table.insert(config.keys, { key = 'phys:F' .. n, mods = 'ALT', action = K.jump_to_tab_key(n) })
    end
  end
end
K.add_keys()

-- 標籤只顯示「圖示 標題」，不顯示序號（261109，仿 Firefox）；打開“標籤對應 F 鍵”時前面加 F1、F2（見上）。
-- 關閉按鈕 × 由標籤欄自己畫
-- fancy 標籤欄不認 Intensity（粗細），所以不再按啟用與否設粗體，啟用標籤靠卡片底色區分
-- 前後不再補空格：卡片自帶內邊距，多出的空格只會讓標題更早被截斷
function K.tab_title_items(tab, hover)
  local pane_obj = tab.active_pane
  local st = program_status(tab, pane_obj) or codex_status(pane_obj)
  if st then
    return status_tab_title(tab, pane_obj, st, hover)
  end
  local title = fit_title(display_title(tab, pane_obj))

  if has_status_icon(title) then
    return title
  end

  local icon
  if pane_obj.domain_name ~= 'local' then
    icon = nf.cod_remote   -- SSH 域的窗格拿不到程序名
  else
    icon = PROCESS_ICONS[proc_base(pane_obj.foreground_process_name)] or nf.cod_terminal
  end
  -- Claude Code 有時程序名是 node.exe，標題裡帶 claude 時也當它。
  -- 看程式自己設的標題，不看換上去的資料夾名：資料夾名帶 claude 的 bash 標籤不算
  if pane_obj.title:lower():find('claude', 1, true) then
    icon = '✦'
  end
  return icon .. ' ' .. title
end

wezterm.on('format-tab-title', function(tab, tabs, panes, cfg, hover, max_width)
  return K.with_tab_key(tab, hover, K.tab_title_items(tab, hover))
end)
end   -- 標籤對應鍵盤 F1–F12、標籤標題


-- =================================================
-- 10. 視窗尺寸 & 預設 Workspace
-- =================================================
-- 新視窗的預設大小（261216）：寬是主屏寬的一半，寬:高 = 1.618（黃金比例），按字號換算成行列數。
-- 帶魚屏這類超寬屏按 16:9 的寬度算；不足 80 列時放大到 80 列，高仍按黃金比例；高不超過螢幕的 85%。
-- 以後開視窗照上一個視窗的大小（下面的 last-window.json），沒記過、在現在的螢幕上放不下才用這個預設值。
-- 螢幕大小不能在配置載入時問（macOS 上會卡死，見第 3 節 system_is_dark 前的說明），
-- 所以開第一個視窗時（gui-startup）問一次，記在 GLOBAL 裡；這之前、沒記下時是 100×30。
-- 字的大小按寬 0.6 個字號、高 1.25 個字號估算（以前按 JetBrains Mono 定的；261211 換成 Maple Mono NF CN，
-- 兩者一格一樣寬、行高一樣，這個估算不用改）；字號的點數按螢幕的 dpi 換成畫素
local function window_cells()
  local scr = wezterm.GLOBAL.main_screen
  if not scr then
    return 100, 30
  end
  local px = config.font_size * scr.dpi / 72
  local cw, ch = px * 0.6, px * 1.25
  local cols = math.floor(math.min(scr.width, scr.height * 16 / 9) * 0.5 / cw)
  cols = math.max(80, math.min(cols, 200))
  local height = math.min(cols * cw / 1.618, scr.height * 0.85)
  return cols, math.max(20, math.floor((height - px * 2.2) / ch))
end

-- 記下主屏的大小，和所有螢幕裡最寬、最高的是多少（判斷上次的視窗放不放得下）；和記過的不一樣返回 true
local function remember_screen()
  local ok, screens = pcall(function() return wezterm.gui.screens() end)
  local main = ok and screens and screens.main
  if not (main and main.width and main.width > 0) then
    return false
  end
  local s = { width = main.width, height = main.height, dpi = main.effective_dpi or 96 }
  s.max_width, s.max_height = s.width, s.height
  for _, sc in pairs(screens.by_name or {}) do
    s.max_width = math.max(s.max_width, sc.width or 0)
    s.max_height = math.max(s.max_height, sc.height or 0)
  end
  local old = wezterm.GLOBAL.main_screen
  wezterm.GLOBAL.main_screen = s
  return not old or old.width ~= s.width or old.height ~= s.height or old.dpi ~= s.dpi
end

-- 新視窗在滑鼠所在的位置開啟（261110）：以游標為中心，放在游標所在那塊螢幕上，
-- 不超出螢幕、不壓住工作列；開始選單、工作列、資料夾右鍵選單、Ctrl+Shift+N 開的視窗都是這樣。
-- 拖出來的標籤、wezterm start --position 指定了位置的視窗不受影響。
-- 自編譯版新加的配置項，官方版和舊版不認識，用 pcall 跳過。
pcall(function() config.new_window_at_mouse_cursor = true end)

-- 預設工作區直接命名為 'main'：首個視窗會建立在這裡
config.default_workspace = 'main'

-- 照上一個視窗的大小開（261216）。視窗大小變了（拖邊框、最大化、還原）時，把它的畫素大小、行列數、
-- 是不是最大化記進 ~/.wezterm-session/last-window.json（一秒內最多寫一次）。最大化時只改 maximized，
-- 大小留著最大化之前的，取消最大化還是原來的大小。全螢幕、最小化時不記。切換焦點不記：新開的視窗
-- 按行列數開，標籤欄估得不準，實際會少一行（macOS 實測 28 行開出來 27 行），記下來下次又少一行。
-- 開第一個視窗時先按記下的行列數開，視窗出來後再用 set_inner_size 改成記下的畫素大小（和重啟恢復一樣），
-- 所以不會一次比一次小；dpi 和記下時不一樣（換了螢幕、改了縮放）時只按行列數，字號改過就按字號比例換算。
-- 記下的大小比現在最大的螢幕還大（比如從外接 4K 屏換回筆電）就不用它，改用上面的預設大小。
-- 放在一個立即呼叫的函式裡：這個檔案頂層的 local 已經快到 Lua 每個函式 200 個的上限（do 塊裡的也算）
;(function()
  local LAST_WINDOW_FILE = SESSION_DIR .. '/last-window.json'

  local function flush()
    wezterm.GLOBAL.last_window_timer = false
    local rec = wezterm.GLOBAL.last_window
    if rec and ensure_session_dir() then
      write_text(LAST_WINDOW_FILE, wezterm.json_encode(rec))
    end
  end

  wezterm.on('window-resized', function(window, pane)
    local okd, d = pcall(function() return window:get_dimensions() end)
    if not (okd and d) or d.is_full_screen then
      return
    end
    local old = wezterm.GLOBAL.last_window or read_json(LAST_WINDOW_FILE) or {}
    local rec
    if d.is_maximized then
      if old.maximized then
        return
      end
      rec = { cols = old.cols, rows = old.rows, pixel_width = old.pixel_width, pixel_height = old.pixel_height,
              font_size = old.font_size, dpi = old.dpi, maximized = true }
    else
      local okt, size = pcall(function() return window:active_tab():get_size() end)
      if not (okt and size) or (size.cols or 0) < 20 or (size.rows or 0) < 5 or (d.pixel_width or 0) <= 0 then
        return   -- 最小化
      end
      -- 最大化、還原的那一下，標籤已經是新的大小、視窗還報舊的（Windows 實測記成 235×56 配 1778×1189），不記
      if (size.pixel_width or 0) > d.pixel_width or (size.pixel_height or 0) > d.pixel_height then
        return
      end
      rec = { cols = size.cols, rows = size.rows, pixel_width = d.pixel_width, pixel_height = d.pixel_height,
              font_size = config.font_size, dpi = d.dpi, maximized = false }
      if old.pixel_width == rec.pixel_width and old.pixel_height == rec.pixel_height and old.maximized == false
        and old.dpi == rec.dpi and old.cols == rec.cols and old.rows == rec.rows then
        return
      end
    end
    wezterm.GLOBAL.last_window = rec
    if not wezterm.GLOBAL.last_window_timer then
      wezterm.GLOBAL.last_window_timer = true
      wezterm.time.call_after(1, flush)
    end
  end)

  -- 上一個視窗：{ cols, rows, maximized, pixel_width, pixel_height }，畫素大小只在 dpi 和主屏一樣時給；
  -- 沒記過、放不下返回 nil
  local function last_window()
    local rec = wezterm.GLOBAL.last_window or read_json(LAST_WINDOW_FILE)
    if not (rec and tonumber(rec.cols) and tonumber(rec.rows)) then
      return nil
    end
    local k = (tonumber(rec.font_size) or config.font_size) / config.font_size
    local w = { cols = math.floor(rec.cols * k + 0.5), rows = math.floor(rec.rows * k + 0.5), maximized = rec.maximized == true }
    if w.cols < 40 or w.rows < 10 or w.cols > 500 or w.rows > 200 then
      return nil
    end
    local scr = wezterm.GLOBAL.main_screen
    local pw, ph = tonumber(rec.pixel_width), tonumber(rec.pixel_height)
    if scr and pw and ph then
      local r = scr.dpi / (tonumber(rec.dpi) or scr.dpi)
      if pw * r > (scr.max_width or scr.width) or ph * r > (scr.max_height or scr.height) then
        return nil
      end
      if r == 1 and k == 1 then
        w.pixel_width, w.pixel_height = pw, ph
      end
    end
    return w
  end

  local function startup_cells()
    local w = last_window()
    if w then
      return w.cols, w.rows
    end
    return window_cells()
  end

  config.initial_cols, config.initial_rows = startup_cells()

  wezterm.on('gui-startup', function(cmd)
    -- 設定裡點了“重啟”：照重啟前的樣子恢復所有視窗（第 5.7 節），這時不再開預設視窗
    local changed = remember_screen()
    if changed then
      -- 之後新開的視窗也照這個大小：配置重新算一次行列數
      wezterm.time.call_after(0.5, function() wezterm.reload_configuration() end)
    end
    if session.restore_pending() then
      return
    end
    local last = last_window()
    local args = cmd or {}
    local sized = args.width or args.height
    local cols, rows = window_cells()
    if last then
      cols, rows = last.cols, last.rows
    end
    args.width = args.width or cols
    args.height = args.height or rows
    local _, _, mw = wezterm.mux.spawn_window(args)
    if not (mw and last and not sized and (last.pixel_width or last.maximized)) then
      return
    end
    -- 改大小、最大化交給這個視窗的 update-status 去做（見下面）：這時多半還拿不到 GUI 視窗；
    -- 用 call_after 等的話，第一次啟動 0.5 秒後重新載入配置，排著的回撥就丟了（macOS 實測最大化沒做）
    wezterm.GLOBAL.startup_window = {
      id = mw:window_id(), at = os.time(),
      pixel_width = last.pixel_width, pixel_height = last.pixel_height, maximized = last.maximized,
    }
  end)

  -- 第一個視窗的 update-status：第一次改成記下的畫素大小，下一次（至少一秒後，視窗早畫過了）再最大化。
  -- 視窗畫出來之前就最大化會一直空白（見 pending_maximize）
  wezterm.on('update-status', function(window, pane)
    local p = wezterm.GLOBAL.startup_window
    if not p or p.id ~= window:window_id() then
      return
    end
    if os.time() - (p.at or 0) > 30 then
      wezterm.GLOBAL.startup_window = nil
      return
    end
    if p.pixel_width then
      pcall(function() window:set_inner_size(p.pixel_width, p.pixel_height) end)
      if p.maximized then
        wezterm.GLOBAL.startup_window = { id = p.id, at = p.at, maximized = true }
        return
      end
    elseif p.maximized then
      pcall(function() window:maximize() end)
    end
    wezterm.GLOBAL.startup_window = nil
  end)
end)()

-- =================================================
-- 11. 超連結規則與本機文件開啟 (Hyperlink Rules & open-uri)
-- =================================================
-- URL / mailto / file:// 由預設規則處理；下方補充本機文件與程式碼路徑（絕對路徑、~、相對路徑、常見文件檔名），
-- 點選時由 open-uri 事件依當前窗格目錄解析並確認本機檔案存在後，交給系統預設應用程式開啟。
config.hyperlink_rules = wezterm.default_hyperlink_rules()

-- 1) 帶明確路徑前綴的檔案/文件（/abs、~/home、./rel、../rel、C:\abs、C:/abs），可附帶 :行[:列] 或 #L行[-L行]
table.insert(config.hyperlink_rules, {
  regex = [==[(?<![\w:/\\@.\-~])((?:~[\\/]|(?:\.\.?[\\/])+|[A-Za-z]:[\\/]|[\\/])[\w.\-/\\@+]+\.[A-Za-z0-9]{1,10}(?::\d+(?::\d+)?|#L\d+(?:-L?\d+)?)?)(?![\w/\\])]==],
  format = 'wezterm-file:$1',
  highlight = 1,
})

-- 2) 帶目錄分隔符的相對檔案路徑（如 docs/guide.md、config/src/builtin.rs:42）
table.insert(config.hyperlink_rules, {
  regex = [==[(?<![\w:/\\@.\-~])([\w.\-@+]+(?:[\\/][\w.\-@+]+)+\.(?i:md|markdown|mdx|txt|pdf|docx?|xlsx?|pptx?|csv|tsv|rtf|odt|ods|odp|pages|numbers|key|epub|html?|xml|svg|png|jpe?g|gif|webp|bmp|ico|jsonc?|jsonl|ya?ml|toml|ini|conf|cfg|log|sql|rst|tex|rs|py|lua|tsx?|jsx?|mjs|cjs|go|java|kt|swift|cc?|cpp|hpp|h|mm?|cs|rb|php|sh|zsh|bash|fish|ps1|bat|css|scss|less|vue|svelte|astro|proto|graphql|plist|strings|iss)(?::\d+(?::\d+)?|#L\d+(?:-L?\d+)?)?)(?![\w/\\])]==],
  format = 'wezterm-file:$1',
  highlight = 1,
})

-- 3) 當前目錄下的常見文件檔名（如 README.md、report.pdf、lighter積分.xlsx）或帶 :行號/#L行號 的程式碼檔名（如 main.rs:42）
table.insert(config.hyperlink_rules, {
  regex = [==[(?<![\w:/\\@.\-~])([\w.\-@+]+\.(?:(?i:md|markdown|mdx|txt|pdf|docx?|xlsx?|pptx?|csv|tsv|rtf|pages|numbers|key|epub|html?|xml|svg|png|jpe?g|gif|webp|jsonc?|jsonl|ya?ml|toml|log)(?::\d+(?::\d+)?|#L\d+(?:-L?\d+)?)?|(?i:rs|py|lua|tsx?|jsx?|go|java|kt|swift|cc?|cpp|hpp|h|sh|zsh|bash|css|scss|vue|svelte|plist|strings)(?::\d+(?::\d+)?|#L\d+(?:-L?\d+)?)))(?![\w/\\])]==],
  format = 'wezterm-file:$1',
  highlight = 1,
})

-- 本機文件與 file:// 連結開啟：包在獨立閉包裡，不佔頂層 local 名額（Lua 主函式上限 200）
do
  (function()
  local function pct_decode(s)
    return (s:gsub('%%(%x%x)', function(hex)
      return string.char(tonumber(hex, 16))
    end))
  end

  local function is_local_file_host(host)
    if not host or host == '' then
      return true
    end
    local h = host:lower()
    if h == 'localhost' or h == '127.0.0.1' then
      return true
    end
    local ok, my_host = pcall(function() return wezterm.hostname() end)
    if ok and my_host and my_host ~= '' then
      local mine = my_host:lower()
      if h == mine or h == mine:gsub('%..*$', '') or mine == h:gsub('%..*$', '') then
        return true
      end
    end
    return false
  end

  local function path_exists(path)
    if not path or path == '' then
      return false
    end
    if file_exists(path) then
      return true
    end
    if wezterm.read_dir then
      local ok, entries = pcall(wezterm.read_dir, path)
      if ok and entries ~= nil then
        return true
      end
      -- Windows 上 io.open 按系統代碼頁解讀路徑，中文等檔名打不開；
      -- 改列出上層目錄（read_dir 支援 Unicode），看檔名在不在裡面
      local parent, name = path:match('^(.*)[\\/]([^\\/]+)$')
      if parent and name then
        if parent == '' then
          parent = '/'
        elseif parent:match('^%a:$') then
          parent = parent .. '\\'
        end
        local ok_p, list = pcall(wezterm.read_dir, parent)
        if ok_p and list then
          local want = IS_WIN and name:lower() or name
          for _, entry in ipairs(list) do
            local base = entry:match('([^\\/]+)$')
            if base and (IS_WIN and base:lower() or base) == want then
              return true
            end
          end
        end
      end
    end
    return false
  end

  local function is_abs_path(path)
    if path:sub(1, 1) == '/' then
      return true
    end
    if path:match('^%a:[\\/]') or path:sub(1, 2) == '\\\\' then
      return true
    end
    return false
  end

  local function join_path(base, rel)
    local sep = (IS_WIN and base:find('\\', 1, true)) and '\\' or '/'
    local b = base:gsub('[\\/]+$', '')
    local r = rel
    while true do
      if r:sub(1, 2) == './' or r:sub(1, 2) == '.\\' then
        r = r:sub(3)
      elseif r:sub(1, 3) == '../' or r:sub(1, 3) == '..\\' then
        local parent = b:match('^(.*)[\\/][^\\/]+$')
        if parent and parent ~= '' then
          b = parent
        elseif b:sub(1, 1) == '/' then
          b = '/'
        end
        r = r:sub(4)
      else
        break
      end
    end
    if b == '/' then
      return '/' .. r
    end
    return b .. sep .. r
  end

  local function expand_and_join(raw, pane)
    local p = raw
    if p == '~' then
      p = wezterm.home_dir
    elseif p:sub(1, 2) == '~/' or p:sub(1, 2) == '~\\' then
      p = wezterm.home_dir .. p:sub(2)
    end
    if not is_abs_path(p) then
      local ok_dom, dom = pcall(function() return pane and pane:get_domain_name() end)
      if not ok_dom or dom ~= 'local' then
        return nil
      end
      local cwd = local_cwd(pane)
      if not cwd or cwd == '' then
        return nil
      end
      p = join_path(cwd, p)
    end
    if IS_WIN then
      p = p:gsub('^/(%a:)', '%1'):gsub('/', '\\')
    end
    return p
  end

  local function resolve_local_path(raw, pane)
    if not raw or raw == '' then
      return nil
    end
    local full = expand_and_join(raw, pane)
    if not full then
      return nil
    end
    if path_exists(full) then
      return full
    end
    local clean = full:gsub('[#?].*$', '')
    if clean ~= full and path_exists(clean) then
      return clean
    end
    local no_line = clean:gsub(':%d+:%d+$', ''):gsub(':%d+$', '')
    if no_line ~= clean and path_exists(no_line) then
      return no_line
    end
    return nil
  end

  local function parse_file_uri(uri)
    local rest = uri:match('^[Ff][Ii][Ll][Ee]://(.*)$')
    if not rest then
      return nil
    end
    local clean = rest:gsub('[#?].*$', '')
    local host, raw_path = clean:match('^([^/]*)(/.*)$')
    if not raw_path or not is_local_file_host(host) then
      return nil
    end
    local decoded = pct_decode(raw_path)
    if IS_WIN then
      decoded = decoded:gsub('^/(%a:)', '%1')
    end
    return decoded
  end

  wezterm.on('open-uri', function(_window, pane, uri)
    if type(uri) ~= 'string' or uri == '' then
      return
    end
    -- 1. file:// URI（如 agy / OSC 8 輸出的 file:///path/to/doc.md#L10-L20）
    if uri:match('^[Ff][Ii][Ll][Ee]://') then
      local raw_path = parse_file_uri(uri)
      local resolved = raw_path and resolve_local_path(raw_path, pane)
      if resolved then
        wezterm.open_with(resolved)
      end
      return false
    end

    -- 2. 本機文件與程式碼路徑（絕對路徑、~、相對路徑，可帶 :行號 或 #L行號）
    local local_raw = uri:match('^wezterm%-file:(.*)$')
    if local_raw then
      local resolved = resolve_local_path(local_raw, pane)
      if resolved then
        wezterm.open_with(resolved)
      end
      return false
    end

    -- 其他協議（http://、https://、mailto:、vscode:// 等）維持 WezTerm 預設開啟
  end)
  end)()
end

return config
