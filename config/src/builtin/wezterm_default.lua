-- WezTerm 内置配置（出厂配置，261204）
--
-- 没有 ~/.wezterm.lua（也没有 ~/.config/wezterm/wezterm.lua、程序旁边的 wezterm.lua）时，程序用这一份：
-- 第一次装好打开就是这个样子。它是照作者日常在 Windows 上用的配置整理出来的，Windows 和 macOS 共用。
--
-- 想改几项时，不用把整份抄过去：~/.wezterm.lua 里写
--     local wezterm = require 'wezterm'
--     local config = require 'wezterm_default'   -- 就是这一份
--     config.font_size = 13                       -- 在下面改自己要的
--     return config
-- 261214 起第一次打开时程序自动写好这样一个文件（模板是旁边的 wezterm_user.lua），之后用的都是它；
-- 只有写不进去、或者用户把它删了，才直接用这一份。
-- 字号只写在 ~/.wezterm.lua 的 config.font_size 那一行，设置页改字号也是改那一行（第 0 节）；
-- 外观、透明这些在设置页改，存在 ~/.wezterm-theme.json，不用改配置。
--
-- 注意：这份配置也会被 require，最外层（不在事件处理函数里）不能调用 wezterm.run_child_process、
-- wezterm.read_dir 这类要等待的函数，require 等不了它们。

local wezterm = require 'wezterm'
local act = wezterm.action
local IS_WIN = wezterm.target_triple:find('windows') ~= nil
local IS_MAC = wezterm.target_triple:find('apple') ~= nil
-- 界面文案里的 Alt 键名：macOS 上叫 Option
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

-- 建目录（已有就不动）。要等子进程，只能在事件处理函数里调，不能在最外层调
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

-- 旧版程序没有的函数（被别的版本 require 时）：当作没有
local function builtin_fn(name)
  local f = wezterm[name]
  return type(f) == 'function' and f or function() return nil end
end

-- Python 3 在哪里：AI 助手和 Alt+S 问 AI 要用（程序替你找：Windows 跳过微软商店的空壳，
-- macOS 不碰没装命令行工具时的 /usr/bin/python3）。第一次问时才找，没有就是 nil
local function python()
  local g = wezterm.GLOBAL
  if g.python_path == nil then
    g.python_path = builtin_fn('python_path')() or false
  end
  return g.python_path or nil
end

-- =================================================
-- 0. 设置页存的偏好（~/.wezterm-theme.json）
-- =================================================
-- { "theme": "termius", "mode": "system", "opacity": true, "font_en": "auto", "font_zh": "auto" }
--   theme      主题，见第 3 节 THEMES 的 id
--   mode       system 跟随系统的深色/浅色，dark 一直深色，light 一直浅色
--   opacity    窗口半透明（Windows 11 的云母效果、macOS 的毛玻璃）
--   font_en    macOS 英文字体：auto（优先系统 Hack）、bundled（内置 Maple Mono NF CN）或系统字体族名
--   font_zh    macOS 中文字体：auto（优先系统苹方 PingFang SC）、bundled 或系统字体族名
-- 文件不存在或写错时用下面的默认值。WEZTERM_THEME_FILE 给测试换文件，不动真的偏好。
-- 261213 以前字号也存在这里（font_size），261214 起改写在配置文件里（见下面），这里的旧值不再读
local THEME_FILE = os.getenv('WEZTERM_THEME_FILE') or (wezterm.home_dir .. '/.wezterm-theme.json')
local DEFAULT_PREFS = { theme = 'termius', mode = 'system', opacity = true, font_en = 'auto', font_zh = 'auto' }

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
    end
  end
  -- 261115–261203 的主题 id：termius-dark 现在是 termius 的深色
  if prefs.theme == 'termius-dark' then
    prefs.theme = 'termius'
  end
  if prefs.mode ~= 'dark' and prefs.mode ~= 'light' then
    prefs.mode = 'system'
  end
  return prefs
end

local PREFS = read_prefs()

-- 改一项偏好：写回文件，重新加载配置，所有窗口一起变
local function save_pref(key, value)
  local prefs = read_prefs()
  prefs[key] = value
  local f = io.open(THEME_FILE, 'w')
  if not f then
    return false, '写不进 ' .. THEME_FILE
  end
  f:write(wezterm.json_encode(prefs))
  f:close()
  wezterm.reload_configuration()
  return true
end

-- 字号（261214）：出厂一律 13，终端、标签栏、命令面板都是 13，统一简单。
-- macOS 按 72 dpi、Windows 按 96 dpi 换算，同样的 13 在 macOS 上看着小一圈，这是有意不分平台的。
-- 用户的字号只写在配置文件（第一次打开时自动生成的 ~/.wezterm.lua）里顶格的一行 config.font_size = 13：
-- 可以直接改那一行，设置页改字号也是改那一行。这份配置加载时先把那一行读出来，
-- 窗口开多大（第 10 节）按它算；配置文件接着也会把 config.font_size 设成同一个数。
local DEFAULT_FONT_SIZE = 13
local FONT_SIZES = { 11, 12, 13, 14, 15, 16, 18 }
-- 用的配置文件。用内置配置时是 ~/.wezterm.lua 本该在的地方，那时还没有这个文件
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

-- 配置文件内容里顶格写的 config.font_size。返回：那一行写的数字（只有一行、= 后面是一个数字时才有）、
-- 顶格写 config.font_size 的行数（= 后面不是单个数字的也算，例如 IS_MAC and 14 or 13）
local function font_size_line(text)
  local size, lines = nil, 0
  for rest in ('\n' .. text):gmatch('\nconfig%.font_size[ \t]*=[ \t]*([^\r\n]*)') do
    lines = lines + 1
    size = tonumber(rest:match('^(%d+%.?%d*)[ \t]*$') or rest:match('^(%d+%.?%d*)[ \t]*%-%-'))
  end
  return lines == 1 and size or nil, lines
end

-- 配置文件里现在写的字号；没有配置文件、没写或写法认不出时是 nil
local function file_font_size()
  local text = read_file(CONFIG_FILE)
  return text and (font_size_line(text)) or nil
end

-- 把字号写进配置文件：改那一行；没有配置文件就照第一次打开时的模板建一个；
-- 文件里没写字号，就在最后的 return config 前面加一行。写好后重新加载，所有窗口一起变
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
      return false, '这个版本的程序不能替你建配置文件'
    end
    new = set_line(template)
  else
    local current, lines = font_size_line(text)
    if lines > 1 then
      return false, path .. ' 里有不止一行 config.font_size，请直接在文件里改'
    elseif lines == 1 and not current then
      return false, path .. ' 里的 config.font_size 不是一个数字，请直接在文件里改'
    elseif lines == 1 then
      new = set_line(text)
    else
      -- 没写字号：加在最后一个顶格的 return config 前面，换行符跟着文件原来的（\r\n 或 \n）
      local s, at = '\n' .. text, nil
      local from = 1
      while true do
        local i = s:find('\nreturn config', from, true)
        if not i then break end
        at, from = i, i + 1
      end
      if not at then
        return false, path .. ' 里找不到 return config，请自己加一行 config.font_size = ' .. value
      end
      local eol = text:find('\r\n', 1, true) and '\r\n' or '\n'
      -- s 里第 at 个字符是 return 前面的换行，text 里 return 从第 at 个字符开始
      new = text:sub(1, at - 1) .. 'config.font_size = ' .. value .. eol .. text:sub(at)
    end
  end
  -- 二进制方式写：Windows 上文本方式会把 \n 都写成 \r\n
  local f = io.open(path, 'wb')
  if not f then
    return false, '写不进 ' .. path
  end
  f:write(new)
  f:close()
  wezterm.reload_configuration()
  return true
end

-- =================================================
-- 1. 核心设置
-- =================================================
-- 用哪个 shell：
--   Windows：装了 Git for Windows 就用 Git Bash（登录 shell，PATH 里有 ls、grep 这些），
--            没有就用 PowerShell 7，再没有就用系统自带的 Windows PowerShell
--   macOS、Linux：系统的登录 shell（macOS 默认 zsh），不用设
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

-- 直接运行 bash.exe 绕开了 git-bash.exe 启动器，要自己补上 Git Bash 的环境：
--   MSYSTEM          Git 2.56 起工具链在 ucrt64，以前在 mingw64，按目录判断
--   MSYS=enable_pcon 用 ConPTY，Claude Code 这类全屏程序重绘更稳
--   CHERE_INVOKING   登录 shell 留在打开时的目录，不跳回 ~
--   PYTHONUTF8 / WSL_UTF8  Python 接管道遇到 ✓ 这类字符不报 GBK 错，wsl.exe 的输出不乱码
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

-- Alt（macOS 的 Option）直接交给 shell：Alt+. 插入上一条命令的最后一个参数、Alt+B/F 按词移动、
-- Alt+Backspace 删词。下面第 6 节绑定了的 Alt 组合不受影响
config.send_composed_key_when_left_alt_is_pressed = false
config.send_composed_key_when_right_alt_is_pressed = false

-- 输入法：候选框用系统自己的窗口（微信输入法在 WezTerm 自己画的组字区里会丢字）
config.use_ime = true
config.ime_preedit_rendering = 'System'

-- Kitty 键盘协议：Claude Code 这类全屏程序能收到更准确的按键（Ctrl+方向键、功能键）
config.enable_kitty_keyboard = true

-- 微信输入法回车上屏时，小写 p~z 会丢或变成 F1~F11：它伪造按键时把字符码当成虚拟键码，
-- win32-input-mode 又把虚拟键码原样交给控制台程序。关掉它，只用解码好的字符
config.allow_win32_input_mode = false

config.scrollback_lines = 10000
config.audible_bell = 'Disabled'
-- 自编译版，不去 GitHub 查官方新版本
config.check_for_updates = false
config.warn_about_missing_glyphs = false

-- =================================================
-- 2. 渲染
-- =================================================
-- Windows 用 OpenGL（底下默认走 ANGLE，见 prefer_egl）：第一次打开比 WebGPU 快（没有着色器编译），
-- 内存也少得多（MSI 实测 4 窗 9 标签 312 MB，WebGPU 1155 MB）。
-- macOS 用 WebGPU（Metal）：261211 在 MacBook 上实测，内存处处更低（footprint 1 窗 63 对 78 MB、
-- 4 窗 9 标签 171 对 336 MB，OpenGL 关掉的窗口还留着绘制面），启动一样快（0.30 对 0.33 秒），
-- 半透明和背景模糊一样；代价是刷屏时多用约 4% 的一个核（44% 对 39%）。
config.front_end = IS_MAC and 'WebGpu' or 'OpenGL'
config.max_fps = 120
config.animation_fps = 60
config.cursor_blink_rate = 600
config.cursor_blink_ease_in = 'Constant'
config.cursor_blink_ease_out = 'Constant'

-- =================================================
-- 3. 外观：主题 × 深色/浅色
-- =================================================
-- 每个主题一对颜色，系统是深色时用 dark、浅色时用 light（设置页可以固定成一边）。
-- 每一边管三样：终端配色（scheme）、标签栏和侧边栏（ui，第 8 节 colors.tab_bar 和 window_frame），
-- 侧边栏的强调色（accent：选中、按钮、你发的消息）。系统换深浅色时 WezTerm 会重新加载配置，跟着变。
-- 出厂默认是 Termius（261204 从 5 种方案里选的，设计稿在 261204出厂配置与深浅主题\设计稿\）。
local THEMES = {
  {
    id = 'termius', name = 'Termius', note = 'Termius 的样子：深色是深海蓝底、绿字，浅色是白底、绿色强调',
    dark = {
      scheme = 'Termius Dark',
      ui = {
        bar = '#141729', title_fg = '#e2e3e8', title_fg_inactive = '#8d91a5',
        active_bg = '#173736', active_fg = '#21b568',
        inactive_bg = '#222538', inactive_fg = '#8d91a5',
        hover_bg = '#2a2e44', hover_fg = '#e2e3e8',
        button_fg = '#8d91a5', button_hover_bg = '#222538', button_hover_fg = '#e2e3e8',
        plus_fg = '#8d91a5', accent = '#21b568',
      },
    },
    light = {
      scheme = 'Termius Light',
      ui = {
        bar = '#eceef4', title_fg = '#1f2a3d', title_fg_inactive = '#5f6678',
        active_bg = '#d6efe1', active_fg = '#0f6e40',
        inactive_bg = '#e1e4ec', inactive_fg = '#5f6678',
        hover_bg = '#d8dce6', hover_fg = '#1f2a3d',
        button_fg = '#5f6678', button_hover_bg = '#dde1ea', button_hover_fg = '#1f2a3d',
        plus_fg = '#5f6678', accent = '#14995a',
      },
    },
  },
  {
    id = 'neutral', name = '中性灰', note = '和 macOS、Windows 11 自己的窗口一个路子：近黑或白底，只用系统蓝点缀',
    dark = {
      scheme = 'Neutral Dark',
      ui = {
        bar = '#151517', title_fg = '#e5e5ea', title_fg_inactive = '#98989f',
        active_bg = '#2c2c2f', active_fg = '#f2f2f7',
        inactive_bg = '#151517', inactive_fg = '#98989f',
        hover_bg = '#232326', hover_fg = '#e5e5ea',
        button_fg = '#98989f', button_hover_bg = '#2c2c2f', button_hover_fg = '#f2f2f7',
        plus_fg = '#98989f', accent = '#0a84ff',
      },
    },
    light = {
      scheme = 'Neutral Light',
      ui = {
        bar = '#f2f2f4', title_fg = '#1d1d1f', title_fg_inactive = '#6e6e73',
        active_bg = '#ffffff', active_fg = '#1d1d1f',
        inactive_bg = '#f2f2f4', inactive_fg = '#6e6e73',
        hover_bg = '#e6e6ea', hover_fg = '#1d1d1f',
        button_fg = '#6e6e73', button_hover_bg = '#e6e6ea', button_hover_fg = '#1d1d1f',
        plus_fg = '#6e6e73', accent = '#007aff',
      },
    },
  },
  {
    id = 'tokyo-night', name = 'Tokyo Night', note = '深蓝紫底、浅蓝白字；浅色是同一作者的 Day 版',
    dark = {
      scheme = 'Tokyo Night',
      ui = {
        bar = '#16161e', title_fg = '#c0caf5', title_fg_inactive = '#737aa2',
        active_bg = '#292e42', active_fg = '#c0caf5',
        inactive_bg = '#16161e', inactive_fg = '#737aa2',
        hover_bg = '#1f2335', hover_fg = '#a9b1d6',
        button_fg = '#a9b1d6', button_hover_bg = '#292e42', button_hover_fg = '#c0caf5',
        plus_fg = '#737aa2', accent = '#7aa2f7',
      },
    },
    light = {
      scheme = 'Tokyo Night Day',
      ui = {
        bar = '#d0d5e3', title_fg = '#3760bf', title_fg_inactive = '#6172b0',
        active_bg = '#e9e9ed', active_fg = '#3760bf',
        inactive_bg = '#d0d5e3', inactive_fg = '#6172b0',
        hover_bg = '#c4c8da', hover_fg = '#3760bf',
        button_fg = '#6172b0', button_hover_bg = '#c4c8da', button_hover_fg = '#3760bf',
        plus_fg = '#6172b0', accent = '#2e7de9',
      },
    },
  },
  {
    id = 'github', name = 'GitHub', note = 'GitHub 网页的配色：深色是蓝黑，浅色是白底黑字，看 diff、日志清楚',
    dark = {
      scheme = 'GitHub Dark',
      ui = {
        bar = '#010409', title_fg = '#e6edf3', title_fg_inactive = '#7d8590',
        active_bg = '#161b22', active_fg = '#e6edf3',
        inactive_bg = '#010409', inactive_fg = '#7d8590',
        hover_bg = '#161b22', hover_fg = '#c9d1d9',
        button_fg = '#7d8590', button_hover_bg = '#161b22', button_hover_fg = '#e6edf3',
        plus_fg = '#7d8590', accent = '#2f81f7',
      },
    },
    light = {
      scheme = 'GitHub Light',
      ui = {
        bar = '#f6f8fa', title_fg = '#1f2328', title_fg_inactive = '#656d76',
        active_bg = '#ffffff', active_fg = '#1f2328',
        inactive_bg = '#f6f8fa', inactive_fg = '#656d76',
        hover_bg = '#eaeef2', hover_fg = '#1f2328',
        button_fg = '#656d76', button_hover_bg = '#eaeef2', button_hover_fg = '#1f2328',
        plus_fg = '#656d76', accent = '#0969da',
      },
    },
  },
  {
    id = 'catppuccin', name = 'Catppuccin', note = '柔和的粉彩：深色 Mocha、浅色 Latte',
    dark = {
      scheme = 'Catppuccin Mocha',
      ui = {
        bar = '#181825', title_fg = '#cdd6f4', title_fg_inactive = '#9399b2',
        active_bg = '#313244', active_fg = '#cdd6f4',
        inactive_bg = '#181825', inactive_fg = '#9399b2',
        hover_bg = '#252536', hover_fg = '#cdd6f4',
        button_fg = '#9399b2', button_hover_bg = '#313244', button_hover_fg = '#cdd6f4',
        plus_fg = '#9399b2', accent = '#cba6f7',
      },
    },
    light = {
      scheme = 'Catppuccin Latte',
      ui = {
        bar = '#e6e9ef', title_fg = '#4c4f69', title_fg_inactive = '#6c6f85',
        active_bg = '#eff1f5', active_fg = '#4c4f69',
        inactive_bg = '#e6e9ef', inactive_fg = '#6c6f85',
        hover_bg = '#dce0e8', hover_fg = '#4c4f69',
        button_fg = '#6c6f85', button_hover_bg = '#dce0e8', button_hover_fg = '#4c4f69',
        plus_fg = '#6c6f85', accent = '#8839ef',
      },
    },
  },
}

-- WezTerm 没带的终端配色。16 色顺序：黑 红 绿 黄 蓝 品红 青 白，然后是亮色版
config.color_schemes = {
  -- 从 Termius 安装包（resources\app.asar 的 colorSchemesArray）原样抄来
  ['Termius Dark'] = {
    foreground = '#21b568', background = '#141729',
    cursor_bg = '#21b568', cursor_fg = '#141729', cursor_border = '#21b568',
    selection_bg = 'rgba(33, 181, 104, 0.5)', selection_fg = 'none',
    ansi = { '#343851', '#f24e50', '#008463', '#eca855', '#08639f', '#c13282', '#2091f6', '#e2e3e8' },
    brights = { '#8d91a5', '#ff7375', '#3ed7be', '#fdc47d', '#6ba0c3', '#ff7dc5', '#44a7ff', '#ffffff' },
    split = '#343851', scrollbar_thumb = '#343851', compose_cursor = '#eca855',
    -- 261204：Claude Code 底部的输入框、选择题（含自己输入的答案）里没指定颜色的字用白色，
    -- 上面的对话记录照旧是 Termius 绿。区域由程序认（屏幕底部倒数第二条整行 ─ 以下）
    claude_code_input_fg = '#ffffff',
  },
  -- Termius 的浅色版，照深色版的色相配的（白底、深字，绿色当强调）
  ['Termius Light'] = {
    foreground = '#1f2a3d', background = '#f7f8fb',
    cursor_bg = '#14995a', cursor_fg = '#ffffff', cursor_border = '#14995a',
    selection_bg = 'rgba(20, 153, 90, 0.22)', selection_fg = 'none',
    ansi = { '#3a4459', '#d93b3d', '#117a48', '#a8650a', '#0b5fa5', '#a8296f', '#0e7fc4', '#8a90a3' },
    brights = { '#5f6678', '#e5534b', '#14995a', '#c27c0e', '#2f7fc1', '#c03b86', '#2496d6', '#6b7285' },
    split = '#d9dce6', scrollbar_thumb = '#c3c7d4', compose_cursor = '#c27c0e',
  },
  ['Neutral Dark'] = {
    foreground = '#e5e5ea', background = '#1c1c1e',
    cursor_bg = '#e5e5ea', cursor_fg = '#1c1c1e', cursor_border = '#e5e5ea',
    selection_bg = 'rgba(10, 132, 255, 0.35)', selection_fg = 'none',
    ansi = { '#3a3a3c', '#ff6961', '#5fd068', '#ffcc4d', '#5aa9ff', '#d68cff', '#5ac8e0', '#e5e5ea' },
    brights = { '#6c6c70', '#ff8a80', '#7ee787', '#ffd866', '#7cbcff', '#e2a8ff', '#7fdcf0', '#ffffff' },
    split = '#2c2c30', scrollbar_thumb = '#48484a', compose_cursor = '#ffcc4d',
  },
  ['Neutral Light'] = {
    foreground = '#1d1d1f', background = '#ffffff',
    cursor_bg = '#1d1d1f', cursor_fg = '#ffffff', cursor_border = '#1d1d1f',
    selection_bg = 'rgba(0, 122, 255, 0.22)', selection_fg = 'none',
    ansi = { '#1d1d1f', '#d70015', '#248a3d', '#a05a00', '#0063e0', '#8944ab', '#00788a', '#8e8e93' },
    brights = { '#6e6e73', '#ff3b30', '#34c759', '#c27c00', '#007aff', '#af52de', '#0fa3b1', '#aeaeb2' },
    split = '#dedee3', scrollbar_thumb = '#c7c7cc', compose_cursor = '#c27c00',
  },
  ['GitHub Light'] = {
    foreground = '#1f2328', background = '#ffffff',
    cursor_bg = '#0969da', cursor_fg = '#ffffff', cursor_border = '#0969da',
    selection_bg = 'rgba(9, 105, 218, 0.2)', selection_fg = 'none',
    ansi = { '#24292f', '#cf222e', '#116329', '#4d2d00', '#0969da', '#8250df', '#1b7c83', '#6e7781' },
    brights = { '#57606a', '#a40e26', '#1a7f37', '#633c01', '#218bff', '#a475f9', '#3192aa', '#8c959f' },
    split = '#d0d7de', scrollbar_thumb = '#d0d7de', compose_cursor = '#bf8700',
  },
}

-- 系统现在是不是深色。改了 ~/.wezterm.lua 由后台线程重新加载时，自编译版给的是界面线程上次看到的。
-- 注意：配置加载时不能调 wezterm.gui.screens()，macOS 上它要读配置，正在加载配置时会卡死（261204 实测）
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
local VARIANT = IS_DARK and THEME.dark or THEME.light
local UI = VARIANT.ui
config.color_scheme = VARIANT.scheme

-- 261213：固定用内置的 Maple Mono NF CN v7.9，不让系统里同名的旧版替代。
local BUNDLED_MAPLE = 'Maple Mono NF CN (WezTerm bundled)'
-- 官网试字台选出的正文特性；标签栏另外设置，继续关闭连字。
local MAPLE_FEATURES = {
  'calt=1', 'cv01=1', 'cv02=1', 'cv05=1', 'cv06=1', 'cv08=1',
  'cv66=1', 'cv96=1', 'cv97=1', 'ss09=1', 'ss10=1', 'ss11=1',
  'zero=0', 'cv03=0', 'cv04=0', 'cv07=0', 'cv09=0', 'cv10=0', 'cv11=0',
  'cv31=0', 'cv32=0', 'cv33=0', 'cv34=0', 'cv35=0', 'cv36=0', 'cv37=0',
  'cv38=0', 'cv39=0', 'cv40=0', 'cv41=0', 'cv42=0', 'cv43=0', 'cv44=0',
  'cv61=0', 'cv62=0', 'cv63=0', 'cv64=0', 'cv65=0', 'cv98=0', 'cv99=0',
  'ss01=0', 'ss02=0', 'ss03=0', 'ss04=0', 'ss05=0', 'ss06=0', 'ss07=0', 'ss08=0',
}

-- macOS 系统字体获取与默认搭配：
-- 英文优先使用系统已安装的 Hack（无中文字形），再由 fallback 走到苹方（PingFang SC），
-- 实现“英文 Hack + 中文苹方”；未安装 Hack 时回退到 Menlo / Monaco，最后才回退内置 Maple Mono。
local MAC_EN_PREFERRED = {
  'Hack', 'Hack Nerd Font Mono', 'Hack Nerd Font',
  'Menlo', 'Monaco', 'SF Mono', 'Courier New', 'PT Mono',
}
local MAC_ZH_PREFERRED = {
  'PingFang SC', 'Hiragino Sans GB', 'STHeiti', 'Heiti SC',
  'PingFang TC', 'PingFang HK', 'Songti SC', 'Kaiti SC',
  'Microsoft YaHei', 'Lantinghei SC',
}

local function load_mac_system_fonts(refresh)
  if not IS_MAC then
    return {}, {}
  end
  local list = builtin_fn('system_fonts')(refresh and true or false)
  if type(list) ~= 'table' then
    list = {}
  end
  local by_family = {}
  for _, info in ipairs(list) do
    if type(info) == 'table' and type(info.family) == 'string' and info.family ~= '' then
      by_family[info.family] = info
    end
  end
  return list, by_family
end

local function resolve_mac_en_font(pref, sys_list, sys_map)
  if pref == 'bundled' then
    return BUNDLED_MAPLE
  end
  if pref and pref ~= '' and pref ~= 'auto' and sys_map[pref] then
    return pref
  end
  for _, family in ipairs(MAC_EN_PREFERRED) do
    if sys_map[family] then
      return family
    end
  end
  for _, info in ipairs(sys_list) do
    if info.monospace and not info.chinese then
      return info.family
    end
  end
  return BUNDLED_MAPLE
end

local function resolve_mac_zh_font(pref, sys_list, sys_map)
  if pref == 'bundled' then
    return BUNDLED_MAPLE
  end
  if pref and pref ~= '' and pref ~= 'auto' and sys_map[pref] then
    return pref
  end
  for _, family in ipairs(MAC_ZH_PREFERRED) do
    if sys_map[family] then
      return family
    end
  end
  for _, info in ipairs(sys_list) do
    if info.chinese then
      return info.family
    end
  end
  return 'PingFang SC'
end

local MAC_SYS_FONTS, MAC_SYS_FONT_MAP = load_mac_system_fonts(false)
local ACTIVE_EN_FONT = IS_MAC and resolve_mac_en_font(PREFS.font_en, MAC_SYS_FONTS, MAC_SYS_FONT_MAP) or BUNDLED_MAPLE
local ACTIVE_ZH_FONT = IS_MAC and resolve_mac_zh_font(PREFS.font_zh, MAC_SYS_FONTS, MAC_SYS_FONT_MAP) or 'Microsoft YaHei UI'

local function build_terminal_font()
  if not IS_MAC or ACTIVE_EN_FONT == BUNDLED_MAPLE then
    local list = {
      { family = BUNDLED_MAPLE, harfbuzz_features = MAPLE_FEATURES },
      { family = 'JetBrains Mono', harfbuzz_features = { 'calt=0', 'clig=0', 'liga=0' } },
      'Symbols Nerd Font Mono',
    }
    if ACTIVE_ZH_FONT ~= BUNDLED_MAPLE then
      table.insert(list, ACTIVE_ZH_FONT)
    end
    if IS_MAC then
      table.insert(list, 'Apple Symbols')
    end
    return wezterm.font_with_fallback(list)
  end
  -- macOS 系统字体搭配：先英文字体（如 Hack），再 Nerd Font 图标，再中文字体（如 PingFang SC）
  local list = {
    ACTIVE_EN_FONT,
    'Symbols Nerd Font Mono',
  }
  if ACTIVE_ZH_FONT and ACTIVE_ZH_FONT ~= ACTIVE_EN_FONT then
    if ACTIVE_ZH_FONT == BUNDLED_MAPLE then
      table.insert(list, { family = BUNDLED_MAPLE, harfbuzz_features = MAPLE_FEATURES })
    else
      table.insert(list, ACTIVE_ZH_FONT)
    end
  end
  table.insert(list, { family = 'JetBrains Mono', harfbuzz_features = { 'calt=0', 'clig=0', 'liga=0' } })
  table.insert(list, 'Apple Symbols')
  return wezterm.font_with_fallback(list)
end

local function build_window_frame_font()
  if not IS_MAC or ACTIVE_EN_FONT == BUNDLED_MAPLE then
    local list = {
      { family = BUNDLED_MAPLE, weight = 'Regular', harfbuzz_features = { 'calt=0', 'clig=0', 'liga=0' } },
      { family = 'JetBrains Mono', weight = 'Regular' },
      -- WezTerm 自带的图标字体，必须排在中文字体前面：有的中文字体（如 HarmonyOS Sans SC）在私有区码位上
      -- 有自己的字形，会把 Nerd Font 的终端图标画成别的符号
      'Symbols Nerd Font Mono',
    }
    if ACTIVE_ZH_FONT ~= BUNDLED_MAPLE then
      table.insert(list, ACTIVE_ZH_FONT)
    end
    -- 单色符号字体排最后，只补前面几个都没有的字符（如 Claude Code 的 ✳），避免被彩色 emoji 字体画成绿色
    table.insert(list, IS_MAC and 'Apple Symbols' or 'Segoe UI Symbol')
    return wezterm.font_with_fallback(list)
  end
  local list = {
    { family = ACTIVE_EN_FONT, weight = 'Regular' },
    'Symbols Nerd Font Mono',
  }
  if ACTIVE_ZH_FONT and ACTIVE_ZH_FONT ~= ACTIVE_EN_FONT then
    if ACTIVE_ZH_FONT == BUNDLED_MAPLE then
      table.insert(list, { family = BUNDLED_MAPLE, weight = 'Regular', harfbuzz_features = { 'calt=0', 'clig=0', 'liga=0' } })
    else
      table.insert(list, { family = ACTIVE_ZH_FONT, weight = 'Regular' })
    end
  end
  table.insert(list, { family = 'JetBrains Mono', weight = 'Regular' })
  table.insert(list, 'Apple Symbols')
  return wezterm.font_with_fallback(list)
end

config.font = build_terminal_font()
-- 字号见第 0 节末尾：配置文件那一行写的，没有就是 13；命令面板（Ctrl+Shift+P）、
-- 字符选择（Ctrl+Shift+U）原来是 14、18，也统一成 13（261214）
config.font_size = file_font_size() or DEFAULT_FONT_SIZE
config.command_palette_font_size = DEFAULT_FONT_SIZE
config.char_select_font_size = DEFAULT_FONT_SIZE
config.default_cursor_style = 'BlinkingBar'

-- 标签栏和窗口按钮合在一起，没有单独的标题栏：Windows 的最小化/最大化/关闭在右上角，
-- macOS 的红绿灯在左上角，都画在标签栏里
config.window_decorations = 'INTEGRATED_BUTTONS|RESIZE'

-- 半透明：Windows 11 用云母（Mica），macOS 加毛玻璃，否则后面的窗口直接透出来很乱。
-- Windows 10 没有云母效果，用不透明的
local WIN_BUILD = IS_WIN and builtin_fn('windows_build')() or nil
local CAN_BLUR = IS_MAC or (IS_WIN and (WIN_BUILD or 0) >= 22000)
if PREFS.opacity and CAN_BLUR then
  config.window_background_opacity = IS_DARK and 0.90 or 0.94
  if IS_WIN then
    config.win32_system_backdrop = 'Mica'
  else
    config.macos_window_background_blur = 40
  end
else
  config.window_background_opacity = 1.0
end

config.window_close_confirmation = 'NeverPrompt'
config.skip_close_confirmation_for_processes_named = {
  'bash', 'bash.exe', 'sh', 'sh.exe', 'zsh', 'zsh.exe', 'fish', 'tmux', 'nu',
  'cmd.exe', 'pwsh.exe', 'powershell.exe', 'wsl.exe', 'wslhost.exe',
  'claude', 'claude.exe', 'node', 'node.exe',
}

-- 下面几项是自编译版加的配置，官方版不认识，用 pcall 跳过
-- 双击标签上的 × 直接关，单击照旧问一下
pcall(function() config.tab_close_button_double_click_closes = true end)
pcall(function() config.tab_close_button_second_click_ms = 1000 end)
-- 标签至少 20 个字宽，标签多了再一起变窄
pcall(function() config.tab_min_width = 20 end)
-- 标签前面的图标占固定宽度，转圈、换图标时标签不跟着变宽变窄
pcall(function() config.tab_icon_width = 1.75 end)
-- 侧边栏的强调色跟主题
pcall(function() config.file_sidebar_accent_color = UI.accent end)

-- 不在前台的窗格暗一点，正在用的那个更显眼；浅色主题暗得少一点
config.inactive_pane_hsb = IS_DARK and { saturation = 0.75, brightness = 0.65 }
  or { saturation = 0.85, brightness = 0.93 }

-- Fancy 标签栏必须开着：窗口按钮、+、侧边栏开关都画在它上面
config.use_fancy_tab_bar = true
config.enable_scroll_bar = false

-- =================================================
-- 5. 启动器（Alt+M / Option+M）：本机装了的 shell，加上 WSL、SSH 这些自动列出的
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
  table.insert(config.launch_menu, { label = '命令提示符', args = { 'cmd.exe' } })
end

-- =================================================
-- 5.5 命令面板 (Snippets + AI)：类似 Termius 的常用命令栏，统一入口 Alt + S
-- =================================================
-- Alt + S 弹出输入框：
--   直接 Enter        → 按分组浏览（含“全部命令”“AI 分析常用命令”）
--   关键词 + Enter    → 搜本地命令库；有命中先列出（第一项可转问 AI），没命中自动问 AI
--   ? 或 ？ 开头      → 跳过本地搜索，直接问 AI
-- 命令库：侧边栏数据目录的 snippets.json（侧边栏“命令”栏增删改的就是它；还没改过时用程序带的入门命令）
--         + ~/.wezterm-ai/snippets_ai.lua（AI 分析生成，AI· 开头）
-- AI 后端：snip_ai.py（OpenAI 兼容接口，默认 DeepSeek），要 Python 3；~/.wezterm-ai/snip_ai.py 存在就用它，否则用程序带的。
--          提问时附带当前窗格环境：本机/远程、系统与 shell、当前目录、屏幕最近几十行（已脱敏）、收藏的命令
-- ✎ = 只填到命令行，自己按 Enter；▶ = 选中后直接执行（run = true）；⚠ = AI 判断为危险操作
-- AI 给出的命令一律只填入，不自动执行；只显示和当前窗格环境匹配的分组（命令库里的 env 字段）
local SNIPPETS_FILE = wezterm.home_dir .. '/.wezterm_snippets.lua'
-- 命令库和主机存在侧边栏自己的数据目录里（snippets.json、hosts.json、keys/），默认 ~/.wezterm-sidebar；
-- 侧边栏“命令”“主机”两栏增删改都写这里，Alt+S 也读这里的 snippets.json。测试时用 WEZTERM_SIDEBAR_DATA 换目录
local SIDEBAR_DATA = (os.getenv('WEZTERM_SIDEBAR_DATA') or (wezterm.home_dir .. '/.wezterm-sidebar')):gsub('\\', '/')
pcall(function() config.file_sidebar_data_dir = SIDEBAR_DATA end)
-- Windows 自带的 ssh 要求私钥文件只有本人能读，放在别的盘上常常不满足；装了 Git 就用 Git 带的 ssh，它不查
if GIT_ROOT then
  pcall(function() config.file_sidebar_ssh_program = (GIT_ROOT:gsub('\\', '/')) .. '/usr/bin/ssh.exe' end)
end

-- snippets.json 转成命令面板用的分组表；没有这个文件返回 nil，出错返回 nil 和原因
local function load_snippets_json()
  local f = io.open(SIDEBAR_DATA .. '/snippets.json', 'r')
  if not f and not file_exists(SNIPPETS_FILE) then
    -- 还没在侧边栏改过命令：用程序带的入门命令（侧边栏“命令”栏这时显示的也是它们）
    local ok, path = pcall(wezterm.builtin_file or error, 'snippets.json')
    f = ok and path and io.open(path, 'r') or nil
  end
  if not f then
    return nil
  end
  local text = f:read('*a')
  f:close()
  local ok, data = pcall(wezterm.json_parse, text)
  if not (ok and type(data) == 'table') then
    return nil, 'snippets.json 格式不对：' .. tostring(data)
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

-- AI 后端 snip_ai.py：自己在 ~/.wezterm-ai 放了一份就用那份，否则用程序带的（第一次用时写到数据目录）
local function ai_script()
  local own = AI_DIR .. '/snip_ai.py'
  if file_exists(own) then
    return own
  end
  local ok, path = pcall(wezterm.builtin_file or error, 'snip_ai.py')
  return ok and path or nil
end

-- 运行 snip_ai.py 的命令行，后面接子命令和参数；用不了时返回 nil 和给用户看的说明
local function ai_command(...)
  local py, script = python(), ai_script()
  if not py then
    return nil, wezterm.python_missing_hint or '没有找到 Python 3，AI 功能要用它'
  end
  if not script then
    return nil, '找不到 AI 脚本 snip_ai.py'
  end
  make_dir(AI_DIR)
  local cmd = { py, '-I', '-X', 'utf8', script }
  for _, a in ipairs { ... } do
    table.insert(cmd, a)
  end
  return cmd
end

-- AI 说还没设好（没有 API Key、模型或接口地址）：打开侧边栏的设置，那里能填
local function is_missing_key(text)
  text = tostring(text or '')
  return text:find('还没有', 1, true) ~= nil
    and (text:find('API Key', 1, true) ~= nil or text:find('打开设置', 1, true) ~= nil)
end

local function show_ai_setup(window, text)
  window:toast_notification('WezTerm AI', text, nil, 10000)
  pcall(function() window:show_sidebar('settings', false) end)
end

-- 手写命令库在前，AI 分析生成的分组追加在后；AI 文件不存在或出错时忽略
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
    window:toast_notification('WezTerm', '命令库加载失败：' .. tostring(data), nil, 6000)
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

-- 记录每次从面板发出的命令，供 AI 分析常用命令（一行一条 JSON）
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

-- 按显示宽度补空格（中文占 2 列），让名称和命令对齐
local function pad(s, width)
  local w = wezterm.column_width(s)
  if w >= width then
    return s .. ' '
  end
  return s .. string.rep(' ', width - w)
end

-- label 只用纯文本：InputSelector 模糊搜索直接匹配 label 原文，带颜色转义码会误命中
local function snippet_label(item, group)
  local first_line = item.cmd:match('^[^\n]*')
  if first_line ~= item.cmd then
    first_line = first_line .. ' …'
  end
  local mark = item.run and '▶ ' or '✎ '
  local prefix = group and pad('[' .. group .. ']', 16) or ''
  return prefix .. mark .. pad(item.name, 26) .. first_line
end

-- 判断当前窗格的环境，用来过滤命令库里带 env 的分组
--   linux:   SSH Domain（mux 远程窗格拿不到进程名）或本地 ssh.exe 连出去的会话
--   gitbash: 本地 bash/sh
--   pwsh:    本地 PowerShell
--   macos:   macOS 本机的 zsh/bash（12-02 起；Windows 上的本机 shell 才是 gitbash）
--   其他本地程序（Claude Code、vim 等 TUI）：WezTerm 默认 shell 就是本机 bash，
--   所以按 gitbash 过滤分组；但第二个返回值为 false，不清空当前行，免得干扰 TUI
local ENV_LABELS = { linux = 'Linux 远程', gitbash = '本机 bash', pwsh = 'PowerShell', macos = '本机 macOS' }
local LOCAL_ENV = IS_MAC and 'macos' or 'gitbash'
local PROC_ENV = {
  ssh = 'linux',
  bash = LOCAL_ENV, sh = LOCAL_ENV, zsh = LOCAL_ENV,
  pwsh = 'pwsh', powershell = 'pwsh',
}

-- 前台是 TUI 程序时，AI 要回答“在这个程序里怎么做”，而不是 shell 命令。
--   shell_prefix：程序里运行 shell 命令的前缀（Claude Code / Codex / pi 都是 !）
--   snippets = false：命令库里的 shell 命令在这个程序里没法用（vim、REPL、数据库客户端…），只走 AI
--   names 匹配进程名/可执行文件名开头（Claude Code 自动更新后进程名会变成 claude.exe.old.xxx），
--   argv 匹配命令行片段（node 写的工具进程名都是 node），title 只用于远程窗格等拿不到进程的情况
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
  { id = 'sql', label = '数据库客户端', snippets = false,
    names = { 'mysql', 'mariadb', 'psql', 'sqlite3', 'duckdb', 'redis-cli', 'mongosh' } },
  { id = 'pager', label = 'less/man', snippets = false, names = { 'less', 'more', 'man' } },
  { id = 'monitor', label = '系统监视器', snippets = false, names = { 'htop', 'btop', 'top', 'btm', 'ntop' } },
  { id = 'lazygit', label = 'lazygit', snippets = false, names = { 'lazygit', 'gitui', 'tig' } },
  { id = 'filemgr', label = '文件管理器', snippets = false, names = { 'yazi', 'ranger', 'lf', 'nnn', 'mc' } },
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
        -- REPL 只在不带脚本参数时算（python foo.py 是在跑脚本，不是交互）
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

-- Windows 没有前台进程组，WezTerm 把“最近启动的进程”当前台（mux/src/localpane.rs find_youngest），
-- 所以 Claude Code 跑命令时前台会是它的子进程 bash.exe。这里从前台进程沿 ppid 往上走到 WezTerm，
-- 得到“shell → 程序 → 子进程”整条链，再从上往下找第一个不是 shell 的程序。
local function process_chain(pane)
  local ok, fg = pcall(function() return pane:get_foreground_process_info() end)
  if not ok or not fg then
    return {}
  end
  local chain, pid = { fg }, fg.ppid
  for _ = 1, 20 do
    local info = pid and pid > 0 and wezterm.procinfo.get_info_for_pid(pid)
    if not info or STOP_PROCS[proc_base(info.name)] then
      break
    end
    table.insert(chain, 1, info)
    pid = info.ppid
  end
  return chain
end

-- 每个窗格最近一次识别到的 TUI，给 collect_context / send_snippet 用
local pane_tui = {}

-- 返回 env, is_shell（前台是否确认为 shell，决定能否安全清空当前行）, tui（TUI_APPS 里的一项或通用描述）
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
      -- 本地 ssh 连出去：远程那头跑的 TUI 只能从标题看
      tui = match_tui_title(pane:get_title())
      pane_tui[id] = tui
      return 'linux', tui == nil, tui
    else
      tui = match_tui(info) or { id = 'other', label = base, argv = info.argv }
      break
    end
  end
  if not tui then
    -- 拿不到进程信息时退回旧办法：只看前台进程名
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

-- 分组没写 env 表示所有环境通用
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

-- 填入命令前先清空当前输入行，避免连续选两条命令被拼在一起
--   bash/zsh（含远程）：Ctrl+E 到行尾，再 Ctrl+U 删到行首
--   PowerShell：PSReadLine 的 Esc = 撤销整行输入
local CLEAR_LINE = { linux = '\x05\x15', gitbash = '\x05\x15', pwsh = '\x1b', macos = '\x05\x15' }

-- 用 paste 方式发送：多行命令不会被逐行提前执行；run = true 时再补一个回车
-- 前台是 TUI 时：
--   - 以 # 开头的是 AI 给的快捷键说明（只能按键完成的操作），不发送，弹通知提示
--   - 命令库里的 shell 命令自动加上程序的 shell 前缀（如 Claude Code 的 !）
--   - ! 开头的先“敲”一个 !（Claude Code 靠按键切到 bash 模式，粘贴进去的 ! 不会切换），其余再粘贴
--   - 一律不自动回车，由用户确认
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

-- 本地搜索：空格分隔的每个关键词都要命中（分组名/名称/命令，不区分大小写），名称命中排前面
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

-- 发给 AI 的环境信息（Python 端再补充本机系统、工具、目录内容并脱敏）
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
  -- 前台 TUI：id/名称 + 进程链（shell → 程序 → 子进程）+ 程序命令行（Python 端脱敏）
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
  table.insert(choices, { id = 'retry', label = '↻ 修改问题重新问' })

  window:perform_action(act.InputSelector {
    title = '🤖 ' .. query .. env_title(env, pane_tui[pane:pane_id()]),
    choices = choices,
    description = 'Enter/单击 = 填入命令行（不执行）   Esc = 关闭   ⚠ = 危险操作，执行前务必确认',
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
    { Text = '  🤖 AI 思考中…  ' },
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
  table.insert(args, '--')   -- 问题以 - 开头时不被当成参数
  table.insert(args, query)
  local ok, out, err = wezterm.run_child_process(args)
  window:set_right_status('')

  local parsed_ok, res = pcall(wezterm.json_parse, out or '')
  if not (ok and parsed_ok and type(res) == 'table') then
    window:toast_notification('WezTerm AI', '调用失败：' .. tostring(err ~= '' and err or out), nil, 8000)
    return
  end
  if not res.ok and is_missing_key(res.error) then
    show_ai_setup(window, res.error)
    return
  end
  if not res.ok or not res.commands or #res.commands == 0 then
    window:toast_notification('WezTerm AI', 'AI 没有给出命令：' .. tostring(res.error or '空结果'), nil, 8000)
    return
  end
  show_ai_results(window, pane, env, is_shell, query, res.commands)
end

local function show_search_results(window, pane, env, is_shell, query, hits, groups)
  local choices, lookup = { { id = 'ai', label = '🤖 让 AI 回答：' .. query } }, {}
  for i, h in ipairs(hits) do
    local id = tostring(i)
    lookup[id] = h.item
    table.insert(choices, { id = id, label = snippet_label(h.item, h.group) })
  end
  table.insert(choices, { id = 'retry', label = '↻ 重新输入' })

  window:perform_action(act.InputSelector {
    title = '命令 · 搜索：' .. query .. env_title(env, pane_tui[pane:pane_id()]),
    choices = choices,
    description = 'Enter/单击 = 选择   Esc = 关闭   / = 继续过滤   ✎ 填入命令行  ▶ 直接执行',
    fuzzy_description = '过滤：',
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

-- group_index 为 nil 时列出全部分组的命令（模糊搜索模式）
local function show_snippets(window, pane, groups, group_index)
  local env, is_shell = pane_env(pane)
  local choices, lookup = {}, {}
  if group_index then
    table.insert(choices, { id = 'back', label = '← 返回分组' })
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
    title = (group_index and ('命令 · ' .. groups[group_index].group) or '命令 · 全部') .. env_title(env, pane_tui[pane:pane_id()]),
    choices = choices,
    fuzzy = not group_index,
    description = 'Enter/单击 = 选择   Esc = 关闭   / = 搜索   ✎ 填入命令行  ▶ 直接执行',
    fuzzy_description = '搜索命令：',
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

-- AI 分析常用命令：在新标签页里跑（要 20~60 秒，发送前会让你确认），结果写入 ~/.wezterm-ai/snippets_ai.lua
local function analyze_with_ai(window, pane)
  local args, why = ai_command('analyze', '--pause')
  if not args then
    window:toast_notification('WezTerm AI', why, nil, 10000)
    return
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
    { id = 'search', label = '🔍 搜索命令 / 🤖 问 AI' },
    { id = 'all', label = '📋 全部命令（实时模糊过滤）' },
    { id = 'ai_analyze', label = '🤖 AI 分析常用命令，更新 AI· 分组' },
  }
  for i, g in ipairs(groups) do
    if group_matches(g, env) then
      table.insert(choices, {
        id = tostring(i),
        label = pad(g.group, 28) .. #(g.items or {}) .. ' 条',
      })
    end
  end

  window:perform_action(act.InputSelector {
    title = '命令 · 分组' .. env_title(env, pane_tui[pane:pane_id()]),
    choices = choices,
    description = 'Enter/单击 = 打开   Esc = 关闭   / = 搜索',
    fuzzy_description = '搜索分组：',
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

-- 输入框的 ↑/↓ 历史：PromptInputLine 每次打开都是空历史（overlay/prompt.rs 里 BasicHistory::default()），
-- 所以打开时临时激活 key table cmd_panel_hist，↑/↓ 由 Lua 处理：End + Ctrl+U 清空，再逐字 SendKey 填入历史问题。
-- 输入框是不在 mux 里的 overlay 窗格，对它调 pane 方法会报错，借此区分“输入框里”和“普通窗格”。
local PROMPT_HISTORY_FILE = AI_DIR .. '/prompt_history.json'
local PROMPT_HISTORY_MAX = 100
local prompt_hist = { active = false, list = {}, idx = 0 }

local function load_prompt_history()
  local f = io.open(PROMPT_HISTORY_FILE, 'r')
  if not f then
    -- 第一次用：从 usage.jsonl 里取以前问过 AI 的问题（新的在前）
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
      -- 不在我们的输入框里（例如 InputSelector，或切到了别的标签页）：按键原样交还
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

-- 统一入口：输入框 → 浏览分组 / 本地搜索 / 问 AI
open_command_panel = function(window, pane, initial)
  local env, is_shell = pane_env(pane)
  prompt_hist.list = load_prompt_history()
  prompt_hist.idx = 0
  prompt_hist.active = true
  window:perform_action(act.ActivateKeyTable { name = 'cmd_panel_hist', one_shot = false }, pane)
  window:perform_action(act.PromptInputLine {
    description = wezterm.format {
      { Foreground = { AnsiColor = 'Aqua' } },
      { Text = '🔍 搜索命令 / 🤖 用自然语言问 AI' .. env_title(env, pane_tui[pane:pane_id()]) },
      { Foreground = { AnsiColor = 'Grey' } },
      { Text = '\r\n   关键词 Enter = 搜命令库（没找到自动问 AI）   ? 开头 = 直接问 AI   ↑/↓ = 历史提问   直接 Enter = 浏览分组   Esc = 取消' },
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
      -- vim、REPL 这类程序里 shell 命令没法用，不搜命令库，直接问 AI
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

-- 侧边栏 AI 视图（261202）：自编译版右侧侧边栏竖条的第二格，一个迷你 AI 对话框。
-- 后端是 snip_ai.py chat（同一个 AI 接口、同一套本机 bash 规则和命令核对）。WezTerm 在两个时候来问 Lua：
--   sidebar-ai-context  发消息时：返回当前窗格环境的 JSON（和 Alt+S 同一套识别：本机/远程、shell、TUI、
--                       收藏的命令），屏幕取最近 120 行，让 AI 看到上一条命令的执行结果
--   sidebar-ai-fill     点命令卡片的“运行”或“填入终端”时：和 Alt+S 选中 AI 候选一样填进终端——shell 先清空当前行，
--                       TUI 里 ! 开头的先敲 !，# 开头的快捷键说明只弹通知。这里只填不回车：第 5 个参数 run 为 true
--                       （点“运行”，12-02 23:30 起）时，WezTerm 在这个函数返回后自己按 Enter（走终端的按键通道，
--                       不会抢在粘贴前面；这里 send_text('\r') 可能比 send_paste 先到），再等命令跑完把屏幕发给 AI。
--                       带 <占位> 的命令是“填入终端”，run 为 false
-- 没有这两个处理函数时 WezTerm 自己凑一份简单的环境（目录、标题、屏幕），填入就直接粘贴。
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

-- Ctrl+Q 用：只关闭当前窗口，其他窗口不受影响
-- 自编译版的所有窗口在同一个进程里，QuitApplication 会不提示就关掉全部窗口，所以不用它。
-- WezTerm 没有“关闭窗口”动作，这里逐个关闭标签，最后一个关掉后窗口自动消失。
-- SSH 标签（multiplexing = 'WezTerm'）直接关闭会杀掉远程会话，所以和 Ctrl+Shift+W 一样先断开（DetachDomain）。
-- 断开按服务器算：同一台服务器在其他窗口里的标签也会一起断开，远程会话都保留。
local function close_current_window(window, _)
  local mux_win = window:mux_window()
  local function tabs()
    -- 标签全是 SSH 时，断开后窗口已经不存在，这时当作没有标签
    local ok, list = pcall(function() return mux_win:tabs() end)
    return ok and list or {}
  end

  -- 先记下用到哪些服务器，再统一断开：断开会把这台服务器的标签一起移除，
  -- 边遍历边断开会读到已经不存在的标签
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
      -- WSL 这类不能断开的域会报错，留给下面当普通标签关闭
      pcall(function() domain:detach() end)
    end
  end

  -- CloseCurrentTab 关的是窗口当前激活的标签，所以每次都重新取
  for _ = 1, #tabs() do
    local ok, tab = pcall(function() return mux_win:active_tab() end)
    if not ok or not tab then break end
    window:perform_action(act.CloseCurrentTab { confirm = false }, tab:active_pane())
  end
end

-- =================================================
-- 5.6 设置（261203 起在右侧侧边栏里）：竖条最下面的齿轮，或 Ctrl+Shift+,（macOS Cmd+,）
-- =================================================
-- 261115–261202 设置是一个单独的标签页，里面是一层层菜单；261203 起整个搬进侧边栏的“设置”栏，
-- 不再开标签页。侧边栏只管画，内容由这里的 sidebar-settings 事件给（第 5.7 节末尾）：
--   外观   深色/浅色/跟随系统、主题、半透明（第 0、3 节）：写进 ~/.wezterm-theme.json；
--          字号写进配置文件 ~/.wezterm.lua 的 config.font_size 那一行（261214）。都重新加载配置，所有窗口一起变
--   AI     接口地址、模型、API Key（任意 OpenAI 兼容接口，261204）、测试连接、恢复默认。
--          读写 ~/.wezterm-ai/.env 由 snip_ai.py 的 settings/models/test/set 子命令做：只改对应那一行，
--          格式对就保存，保存后测一次连接；换 key 和恢复默认前把旧 .env 备份成 .env.bak-日期。
--          没设的项用程序自带的 ai_defaults.json（DeepSeek），自带的 key 只发给默认的接口地址
--   会话   重启（有窗格在忙时列出来，点一下跳过去）、取消重启、恢复窗口
--   配置文件 用的是内置配置还是自己的 ~/.wezterm.lua；可以替你建一份自己的
--   快捷键 一览
-- 齿轮只在侧边栏竖条上，标签栏上不显示（这份配置只跟带侧边栏设置的自编译版一起发）
local SIDEBAR_HAS_SETTINGS = true
pcall(function() config.show_settings_button_in_tab_bar = not SIDEBAR_HAS_SETTINGS end)

local session = {}   -- 重启恢复，第 5.7 节填进去

-- 以前的设置标签页记在 wezterm.GLOBAL 里（settings_tab_<窗格号>）。换版本前开着的设置页
-- 重启时照旧不存，所以这两个函数留着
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

-- 调 snip_ai.py 的设置子命令：成功返回结果表，失败返回 nil 和原因。
-- busy_text 为 nil 时不动标签栏右边（那里可能正显示着“等窗格空闲后重启”）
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
    return nil, (err and err ~= '') and err or (out ~= '' and out or '没有输出')
  end
  if not res.ok then
    return nil, tostring(res.error)
  end
  return res
end

-- 改 AI 设置（set 子命令）后给人看的结果：只要格式对就已经保存了，再说一句测得怎么样。
-- 返回 (ok, 文字, 已保存)，直接交给 done()：保存了但测试没过时 ok 是 false，已保存是 true，框里照样清空
local function ai_save_message(r, e, what)
  if not r then
    return false, '没保存：' .. tostring(e)
  end
  if r.test_error then
    -- 缺项就直接说缺哪几项（人已经在设置页了，不用后台那句“打开设置……”）
    local missing = {}
    if (r.base_url or '') == '' then table.insert(missing, '接口地址') end
    if r.has_key == false then table.insert(missing, 'API Key') end
    if (r.model or '') == '' then table.insert(missing, '模型') end
    if #missing > 0 then
      return false, what .. '；还要填上' .. table.concat(missing, '和') .. '才能用', true
    end
    return false, what .. '；但现在还用不了：' .. tostring(r.test_error), true
  end
  local t = r.test or {}
  if t.model_ok == false then
    return false, what .. '；接口和 key 能用，但这家没有模型 ' .. tostring(t.model) .. '，点“看看有哪些模型”换一个', true
  end
  return true, what .. string.format('，测试连接正常（%.1f 秒）', (t.ms or 0) / 1000)
end

-- 齿轮和 Ctrl+Shift+, 的入口：侧边栏显示“设置”，已经显示着就收起
local function open_settings(window, pane)
  local ok, err = pcall(function() window:show_sidebar('settings', true) end)
  if not ok then
    window:toast_notification('WezTerm 设置',
      '这个版本的 WezTerm 还没有侧边栏设置，重启换上新版再用（' .. tostring(err) .. '）', nil, 8000)
  end
end

-- 标签栏齿轮（没有侧边栏的版本才显示）：左键、右键都打开设置；return false 不让 WezTerm 再做默认动作
wezterm.on('settings-button-click', function(window, pane, button)
  if button ~= 'Middle' then
    open_settings(window, pane)
  end
  return false
end)

-- =================================================
-- 5.7 重启恢复（261115）：像 Chrome 更新那样，重启后所有窗口照原样回来
-- =================================================
-- 设置里的“重启”：先保存所有窗口、标签、分屏、目录、屏幕内容和 Claude Code / pi 会话，
-- 有窗格在忙就等它空闲，然后程序自己再启动一份（wezterm.spawn_replacement，新的那份等这个进程退出才开窗口），
-- 这个进程退出。装过新版的话，起来的就是新版。
-- 新进程的 gui-startup 照原样恢复：Claude Code 窗格运行 claude --resume <会话 ID>，pi 窗格运行
-- pi --session <会话文件>，shell 窗格回到原来的目录，原来屏幕上的内容重新显示出来（只能看，不能再操作）。
-- 平时最多每 5 分钟也存一次（窗口有动静时才存）：WezTerm 崩溃、电脑重启后，设置里的“恢复窗口”能打开上次的样子。
-- 恢复不了的是正在跑的程序本身（编译、REPL、vim 里没保存的内容），所以重启前要等空闲。
--
-- 文件都在 ~/.wezterm-session/（测试时用 WEZTERM_SESSION_DIR 换目录）：
--   session.json        这个进程最近一次保存的样子
--   last-session.json   上一个进程最后保存的样子（这个进程第一次保存时，把上一个进程留下的 session.json 改名过来）
--   restore-pending     重启前写下，新进程的 gui-startup 看到它就自动恢复，恢复前删掉
--   agents/<进程号>-<窗格号>.json   Claude Code hook 和 pi 扩展写的（装了才有）：窗格里是哪个会话、忙不忙
local SESSION_DIR = (os.getenv('WEZTERM_SESSION_DIR') or (wezterm.home_dir .. '/.wezterm-session')):gsub('\\', '/')
local SESSION_FILE = SESSION_DIR .. '/session.json'
local LAST_SESSION_FILE = SESSION_DIR .. '/last-session.json'
local RESTORE_PENDING = SESSION_DIR .. '/restore-pending'
local AGENTS_DIR = SESSION_DIR .. '/agents'
local SAVE_EVERY = 300        -- 自动保存的间隔（秒）
local SCREEN_LINES = 1000     -- 每个 shell 窗格最多存多少行屏幕内容
local GUI_PID = wezterm.procinfo.pid()
-- 测试时换成假的 claude、pi（DevWezTerm\test\restart.py）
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

-- 先写临时文件再换上去：写到一半崩溃，留下的也是完整的旧文件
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

-- 当前目录来自 ~/.bashrc 的 OSC 7，形如 /D:/xxx，去掉开头的斜杠
local function local_cwd(pane)
  local ok, url = pcall(function() return pane:get_current_working_dir() end)
  if ok and url and url.file_path and url.file_path ~= '' then
    return (url.file_path:gsub('^/(%a:)', '%1'))
  end
end

-- Git Bash 里在跑的程序。WezTerm 看不到 MSYS 程序（sleep、ssh、vim、less 这类 Git 自带的）：
--   1. 它找前台进程时跳过没有控制台的子进程（mux/src/localpane.rs find_youngest）；
--   2. 从 shell 往下找也找不到：bash 先 fork 出一个 bash.exe，它 exec 成 sleep.exe 后自己就退出了，
--      Windows 记的 sleep.exe 的父进程已经不存在，父子关系只在 MSYS 自己的进程表里。
-- 所以问 Git 自带的 ps（一次约 50 毫秒）：WINPID 一列对上窗格里 shell 的进程号，再顺着 PPID 往下找。
-- 同一秒内只问一次，所有窗格共用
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
      -- 例：    11691   11690   11691       4336  ?   197609 19:51:05 /usr/bin/sleep（开头可能多一个状态字母）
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

-- 窗格进程链里的 shell 底下，第一个不是 shell 的 MSYS 程序名；没有返回 nil
local function msys_program(chain)
  -- 只有 Git Bash 需要：macOS、Linux 上前台进程本来就准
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

-- 窗格里在跑什么、忙不忙：
--   kind = claude / pi / shell / other（别的程序）/ remote（SSH 域，远端会话一直在服务器上）
--   busy = true 在干活，false 空闲，nil 看不出来（装扩展之前就开着的 pi）
-- Claude Code 先看标题开头的图标：✳ 是空闲，◐、⠂ 这类转圈的是在干活；
-- 标题里没有图标时，看 hook 记的（发消息时记“忙”，回答完的 Stop 记“空闲”）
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
  -- 程序自己报的状态（OSC 7501，见第 9 节 format-tab-title 前面）最准，有就先用它；
  -- 等你批准、回答也算忙：这时重启，它手上这一轮就丢了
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

-- 屏幕内容（带颜色），去掉末尾没用到的空行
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

-- Claude Code 要回到启动它的那个目录才 --resume 得到：会话按启动目录存在
-- ~/.claude/projects/<目录名里不是字母数字的字符都换成 -> 下。hook 记的 cwd 会跟着
-- Claude Code 的 Bash 工具 cd 走（实测 6 个会话里 1 个已经不是启动目录），
-- 所以拿窗格的目录、hook 记的目录去对 transcript 所在的文件夹名，对上的才是
local function claude_dir(pane, st)
  local want = (st.transcript or ''):match('([^\\/]+)[\\/][^\\/]+$')
  local here = local_cwd(pane)
  local function name(path)
    return (path:gsub('[\1-\127\194-\244][\128-\191]*', function(c)   -- 一个 UTF-8 字符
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
      -- get_position 是自编译版第 13 个提交加的，旧版没有：恢复时窗口开在鼠标所在的地方
      local okp, pos = pcall(function() return gw:get_position() end)
      if okp and pos then
        w.x, w.y = pos.x, pos.y
      end
    end
    local back_to   -- 激活的是设置页时，恢复后激活打开设置页之前的那个标签
    local saved_tabs = {}
    for _, ti in ipairs(mw:tabs_with_info()) do
      -- 刚关掉的标签可能还在列表里，再问它会报“tab id not found”，当它没有窗格
      local okp, infos = pcall(function() return ti.tab:panes_with_info() end)
      local okt, title = pcall(function() return ti.tab:get_title() end)
      local t = { title = okt and title or '', active = ti.is_active, panes = {} }
      local has_local = false
      for _, info in ipairs(okp and infos or {}) do
        local p = info.pane
        -- 设置页不存（第 5.6 节）：恢复出来只是一个空的 cmd。只有设置页的标签因此也不存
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
      -- 全是 SSH 的标签不存：重新连上服务器时，服务器那边的标签自己会回来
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

-- 删掉已经不在的 WezTerm 进程留下的会话记录：重启后窗格号从头编，旧记录没用了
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
    return false, '建不了 ' .. SESSION_DIR
  end
  local g = wezterm.GLOBAL
  if not g.session_rotated then
    -- 这个进程第一次保存：上一个进程留下的 session.json 改名成 last-session.json，崩溃、关机前的样子还能恢复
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

-- 上一个进程留下的样子：还没改名的 session.json，或者 last-session.json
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

-- 按保存时的位置把一个标签里的窗格重新分出来：
-- 找一条从头切到底的竖线（或横线）把窗格分成两组，先把右边（下边）那组分出来，两组再各自往下分。
-- 窗格之间的分隔线占 1 格。分的大小按比例给，窗口之后改了大小也对得上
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

-- 原来屏幕上的内容这样放回去：建窗格时让它先 cat 出保存的屏幕，再 exec 成平时的 shell。
-- 不用 pane:inject_output 事后写进去，那样不经过 ConPTY：
--   1. 晚了一步的话，bash 的提示符已经先出来了，旧内容写在了提示符后面（实测 6 次里 2 次）；
--   2. ConPTY 不知道屏幕上多了这些行，它按自己记的行号移动光标时会错位。
-- 屏幕内容先写进 screens/ 下的文件，cat 完就删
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
-- 窗格先别打印：等整个恢复做完（分屏、改窗口大小）再删掉这些 .wait 文件放行。
-- 先打印再改窗格大小的话，ConPTY 和 WezTerm 各自重新折行，行数对不上，
-- 光标错开一行，说明行被新提示符盖掉（实测 6 次里 1 次）
local screen_waits = {}
-- 要最大化的窗口，等整个恢复做完、窗口画过之后再最大化（261129）。恢复的时候界面线程一直在忙，
-- 新窗口一帧都还没画；这时就最大化的话，这个窗口从此一直是空白（OpenGL，灰黑一片，截图是白的），
-- 还原再最大化也救不回来。实测：恢复最大化的窗口必现（右边竖屏、主屏都一样），不最大化的大窗口没事
local pending_maximize = {}
local MAXIMIZE_AFTER = 0.5   -- 恢复做完以后多少秒再最大化

-- 建这个窗格时要运行的命令；nil 就是平时的 shell（Claude Code、pi 窗格之后再打命令）
local function spawn_args(p, snap)
  if p.kind == 'claude' or p.kind == 'pi' or not RESTORE_BASH or not ensure_dir(SCREENS_DIR) then
    return nil
  end
  local when = (snap.saved_at or ''):sub(6, 16)
  local note
  if p.kind == 'remote' then
    note = '这里原来是 SSH 窗格（' .. tostring(p.domain) .. '），连上服务器后它在自己的标签里'
  elseif p.kind == 'other' then
    note = '以上是 ' .. when .. ' 保存的内容，当时在运行 ' .. tostring(p.program)
  else
    note = '以上是 ' .. when .. ' 保存的内容'
  end
  -- 开头先 \27[0m：保存的最后一行可能没有收尾的颜色复位，说明行会沾上提示符的颜色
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
      -- 分出来的新窗格最后落在 b 的左上角那个（first_of）上，按它来建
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
  -- 分不出来（不该出现）：只恢复左上角那个
  first_of(list).obj = obj
end

-- 窗格分好以后，Claude Code / pi 窗格打进接着原会话的命令。
-- 命令前面空一格：窗口刚改过大小时，Git Bash 偶尔吞掉下一个输入的字符
-- （实测 8 次里 1 次 echo 变成 cho），吞掉的是空格就没事；空格开头的命令也不进 bash 历史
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
  -- 一开始就按原来的行列数建窗口，再分屏：先分屏再改窗口大小的话，
  -- 缩掉的宽度全扣在右边（下边）那个窗格上，比例就不对了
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
  -- 保存时最小化的窗口没有位置（get_position 给 nil），大小也不可信，都按默认打开
  if gw and w.x and (w.pixel_width or 0) > 0 and (w.pixel_height or 0) > 0 then
    gw:set_inner_size(w.pixel_width, w.pixel_height)
  end
  if gw and w.maximized then
    table.insert(pending_maximize, gw)   -- 见 pending_maximize：不能马上最大化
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
  -- 别的进程留下的屏幕文件（窗格没起来，没轮到 cat 完删掉）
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
      wezterm.log_error('恢复窗口失败：' .. tostring(n))
    end
  end
  for _, name in ipairs((snap and snap.domains) or {}) do
    local d = wezterm.mux.get_domain(name)
    if d then
      pcall(function() d:attach() end)
    end
  end
  -- 改窗口大小（set_inner_size）是异步的，稍等一下再让窗格打印原来的屏幕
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
  -- 恢复过的这份不再出现在“恢复窗口”里：重启后它就是上一个进程的 session.json，再选一次会多开一套
  if tabs > 0 then
    wezterm.GLOBAL.restored_saved_at = snap.saved_at
  end
  return tabs
end

-- 装在 WezTerm 目录里的版本，和正在运行的比，就知道装没装新版（装新版只换文件，不动运行中的）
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

-- 等空闲时的提示，写在每个窗口标签栏的右边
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
    window:toast_notification('WezTerm 重启', '没重启：保存不了窗口（' .. tostring(err) .. '）', nil, 8000)
    return
  end
  write_text(RESTORE_PENDING, tostring(os.time()))
  -- 新的一份由程序自己启动，命令行和这个进程一样（--config-file、--class 这些都带上）
  local spawn = wezterm.spawn_replacement
  local okh, e = false, '这个版本的 WezTerm 不能自己重启'
  if type(spawn) == 'function' then
    okh, e = pcall(spawn)
  end
  if not okh then
    os.remove(RESTORE_PENDING)
    window:toast_notification('WezTerm 重启', '没重启：' .. tostring(e), nil, 8000)
    return
  end
  -- 用这时激活的窗格：点“重启”的那一刻的窗格可能已经关了，perform_action 给它会报“pane id 无效”
  window:perform_action(act.QuitApplication, window:active_pane())
end

local function busy_panes()
  local list = {}
  for _, mw in ipairs(wezterm.mux.all_windows()) do
    for _, tab in ipairs(mw:tabs()) do
      -- 刚关掉的标签（比如设置页）可能还在列表里，再问它会报“tab id not found”，跳过
      local ok, panes = pcall(function() return tab:panes() end)
      for _, p in ipairs(ok and panes or {}) do
        local st = not is_settings_pane(p) and pane_state(p)   -- 设置页不算在忙
        if st and st.busy ~= false then
          table.insert(list, { pane = p, state = st })
        end
      end
    end
  end
  return list
end

-- 等空闲：每 3 秒查一次，都空了就重启。不能挂在 update-status 上：它只在窗口有动静
-- （有输出、切换焦点、标题变了）之后才再触发，窗口都安静时一直不来（实测 10 秒只来了 2 次）
local function wait_loop(token)
  local g = wezterm.GLOBAL
  if not g.restart_wait_since or g.restart_wait_token ~= token then
    return   -- 取消了，或者又开始了一轮新的等待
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
  show_wait_status('等 ' .. #busy .. ' 个窗格空闲后重启')
  wezterm.time.call_after(3, function() wait_loop(token) end)
end

local function start_waiting()
  local g = wezterm.GLOBAL
  local token = os.time() .. '-' .. math.random(1, 1000000000)
  g.restart_wait_since, g.restart_wait_token = os.time(), token
  wait_loop(token)
end

local function busy_label(b)
  local st = b.state
  local what
  if st.kind == 'claude' then
    what = st.busy == nil and 'Claude Code 看不出忙不忙' or 'Claude Code 在干活'
  elseif st.kind == 'pi' then
    what = st.busy == nil and 'pi 看不出忙不忙（装扩展之前开的）' or 'pi 在干活'
  else
    what = '在运行 ' .. tostring(st.program)
  end
  return what .. '：' .. wezterm.truncate_right(b.pane:get_title(), 40)
end

local function jump_to(pane_id)
  local ok, p = pcall(wezterm.mux.get_pane, pane_id)   -- 窗格已经关了会报错，不是返回 nil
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

-- 菜单里“重启”那一行的说明
session.restart_note = function()
  local v = installed_version()
  if v and v ~= wezterm.version then
    return '换上新装的 ' .. v .. '：先保存所有窗口，空闲时重启，照原样打开'
  end
  return '保存所有窗口，重启 WezTerm 后照原样打开（现在是 ' .. wezterm.version .. '，没有新装的版本）'
end

session.previous = function()
  local s = previous_session()
  if s and count_tabs(s) > 0 and s.saved_at ~= wezterm.GLOBAL.restored_saved_at then
    return s, string.format('打开 %s 保存的 %d 个窗口、%d 个标签（WezTerm 崩溃、关机前的样子）',
      (s.saved_at or ''):sub(6, 16), #s.windows, count_tabs(s))
  end
end

-- 在忙的窗格：{ pane_id, label }，给侧边栏设置列出来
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
    window:toast_notification('WezTerm 恢复窗口', '没有能恢复的窗口', nil, 6000)
  end
end

-- 重启后新进程的 gui-startup 调用：有 restore-pending 就照保存的样子恢复，恢复了返回 true
session.restore_pending = function()
  local stamp = tonumber(read_text(RESTORE_PENDING) or '')
  if not stamp then
    return false
  end
  os.remove(RESTORE_PENDING)
  -- 太久以前留下的（比如重启助手当时没启动成功）不算
  if os.time() - stamp > 600 then
    return false
  end
  return restore_session(read_json(SESSION_FILE)) > 0
end

-- 侧边栏“设置”栏的内容和操作（第 5.6 节）。侧边栏发来 {"op": "...", "value": "..."}，
-- 这里做完那件事，返回整页要显示的内容（JSON，格式见 sidebar/settings.rs 开头），message 是结果。
-- op：state 只读；theme 换主题；models 查接口的模型列表（查到后列成可点的选项）；
-- base_url / model / key 改接口地址、模型、API Key；ai_reset 恢复默认；test 测试连接；restart（wait/now）重启；
-- restart_cancel 取消等待；restore 恢复上次的窗口；jump 跳到在忙的窗格；
-- font_size 改字号（写进配置文件，见第 0 节末尾）；make_config 建配置文件；open_config 打开它

local function settings_keys_text()
  local mod = IS_MAC and 'Cmd' or 'Ctrl'
  local lines = IS_MAC and {
    'Cmd+B          显示/隐藏侧边栏',
    'Cmd+,          打开/收起设置',
    'Option+S       命令面板（搜命令、问 AI）',
    'Cmd+T          新标签',
    'Cmd+W          关闭窗格或标签',
    'Cmd+Option+Shift+方向键  分屏',
    'Cmd+Option+方向键        切换窗格',
    'Option+X       关闭当前窗格',
  } or {
    'Ctrl+B         显示/隐藏侧边栏',
    'Ctrl+Shift+,   打开/收起设置',
    'Alt+S          命令面板（搜命令、问 AI）',
    'Ctrl+T         新标签',
    'Ctrl+Shift+W   关闭窗格或标签',
    'Alt+Shift+方向键  分屏',
    'Alt+方向键        切换窗格',
    'Alt+X          关闭当前窗格',
  }
  table.insert(lines, '侧边栏输入框里：Esc 键盘还给终端，Tab 下一项')
  return table.concat(lines, '\n'), mod
end

local function settings_state(window)
  local sections = {}

  -- 用文件里现在的偏好，不用这份配置加载时的：刚改完、新配置还没加载好时也显示对的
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
    table.insert(themes, { label = t.name, value = t.id })
  end
  -- 字号读配置文件里的那一行（刚改完、新配置还没加载好时也对）；没写那一行时是配置里实际的
  local size = file_font_size() or config.font_size or DEFAULT_FONT_SIZE
  local size_list = {}
  local listed = false
  for _, n in ipairs(FONT_SIZES) do
    table.insert(size_list, n)
    listed = listed or n == size
  end
  if not listed then
    -- 自己在文件里写的字号（比如 13.5）不在列表里：也列出来，好显示成选中
    table.insert(size_list, size)
    table.sort(size_list)
  end
  local sizes = {}
  for _, n in ipairs(size_list) do
    table.insert(sizes, { label = string.format('%g', n), value = string.format('%g', n) })
  end
  local looks = {
    { kind = 'choice', label = '深色 / 浅色', op = 'mode', value = prefs.mode, options = {
        { label = '跟随系统', value = 'system' },
        { label = '浅色', value = 'light' },
        { label = '深色', value = 'dark' },
      },
      note = prefs.mode == 'system'
        and ('跟随系统，现在是' .. (dark and '深色' or '浅色') .. '；系统切换时跟着变')
        or ('一直用' .. (dark and '深色' or '浅色')) },
    { kind = 'choice', label = '主题', op = 'theme', value = theme.id, options = themes,
      note = theme.note .. '；所有窗口一起变，重开 WezTerm 也保留' },
    { kind = 'choice', label = '字号', op = 'font_size', value = string.format('%g', size),
      options = sizes, note = '终端里的字，标签栏不变。写在 ' .. CONFIG_FILE
        .. ' 的 config.font_size 那一行，也可以直接改那里' },
  }
  if CAN_BLUR then
    table.insert(looks, { kind = 'choice', label = '半透明', op = 'opacity',
      value = prefs.opacity and 'on' or 'off',
      options = { { label = '开', value = 'on' }, { label = '关', value = 'off' } },
      note = IS_WIN and '窗口后面透出一点桌面颜色（Windows 11 的云母效果）' or '窗口后面透出一点模糊的桌面（毛玻璃）' })
  end
  if IS_MAC then
    local sys_list, sys_map = load_mac_system_fonts(false)
    local cur_en = resolve_mac_en_font(prefs.font_en, sys_list, sys_map)
    local cur_zh = resolve_mac_zh_font(prefs.font_zh, sys_list, sys_map)
    local function font_display(family)
      if family == BUNDLED_MAPLE then
        return 'Maple Mono NF CN（内置）'
      end
      local info = sys_map[family]
      if info and info.localized_name and info.localized_name ~= '' and info.localized_name ~= family then
        return info.localized_name .. '（' .. family .. '）'
      end
      return family
    end
    local function font_chip_label(family)
      local info = sys_map[family]
      if info and info.localized_name and info.localized_name ~= '' then
        return info.localized_name
      end
      return family
    end

    -- 英文字体选项：自动（优先 Hack）+ 内置 Maple + macOS 已安装的等宽字体
    local en_opts = {
      { label = '自动（优先 Hack）', value = 'auto' },
      { label = 'Maple Mono（内置）', value = 'bundled' },
    }
    local en_seen = { auto = true, bundled = true }
    local function add_en(family)
      if not family or en_seen[family] or not sys_map[family] then return end
      en_seen[family] = true
      table.insert(en_opts, { label = font_chip_label(family), value = family })
    end
    for _, family in ipairs(MAC_EN_PREFERRED) do
      add_en(family)
    end
    for _, info in ipairs(sys_list) do
      if info.monospace and not info.chinese and info.user_installed then
        add_en(info.family)
      end
    end
    for _, info in ipairs(sys_list) do
      if info.monospace and not info.chinese then
        add_en(info.family)
      end
    end
    if prefs.font_en ~= 'auto' and prefs.font_en ~= 'bundled' and sys_map[prefs.font_en] then
      add_en(prefs.font_en)
    end
    local en_value = (prefs.font_en == 'auto' or prefs.font_en == 'bundled' or sys_map[prefs.font_en])
      and prefs.font_en or 'auto'
    local en_note = en_value == 'auto'
      and ('当前自动选用：' .. font_display(cur_en) .. '（共检测到 ' .. #sys_list .. ' 个 macOS 系统字体）')
      or ('当前使用：' .. font_display(cur_en) .. '；纯英文等宽字体会把中文交给下面的中文字体渲染')
    table.insert(looks, {
      kind = 'choice',
      label = '英文字体（macOS 系统字体）',
      op = 'font_en',
      value = en_value,
      options = en_opts,
      note = en_note,
    })

    -- 中文字体选项：自动（优先苹方）+ 内置 Maple + 常用/用户安装中文字体（可展开全部）
    local zh_opts = {
      { label = '自动（优先苹方）', value = 'auto' },
      { label = 'Maple Mono（内置）', value = 'bundled' },
    }
    local zh_seen = { auto = true, bundled = true }
    local function add_zh(family)
      if not family or zh_seen[family] or not sys_map[family] then return end
      zh_seen[family] = true
      table.insert(zh_opts, { label = font_chip_label(family), value = family })
    end
    for _, family in ipairs(MAC_ZH_PREFERRED) do
      add_zh(family)
    end
    local total_zh = 0
    for _, info in ipairs(sys_list) do
      if info.chinese then
        total_zh = total_zh + 1
        if info.user_installed or wezterm.GLOBAL.show_all_zh_fonts then
          add_zh(info.family)
        end
      end
    end
    if prefs.font_zh ~= 'auto' and prefs.font_zh ~= 'bundled' and sys_map[prefs.font_zh] then
      add_zh(prefs.font_zh)
    end
    local zh_value = (prefs.font_zh == 'auto' or prefs.font_zh == 'bundled' or sys_map[prefs.font_zh])
      and prefs.font_zh or 'auto'
    local zh_note
    if cur_en == BUNDLED_MAPLE then
      zh_note = '当前英文字体是内置 Maple Mono（自带中文），要让中文使用苹方请将英文字体选为 Hack 等纯英文字体'
    else
      zh_note = '当前使用：' .. font_display(cur_zh) .. '，与英文字体 ' .. font_display(cur_en) .. ' 搭配'
    end
    table.insert(looks, {
      kind = 'choice',
      label = '中文字体（macOS 系统字体）',
      op = 'font_zh',
      value = zh_value,
      options = zh_opts,
      note = zh_note,
    })

    local font_buttons = { { text = '重新扫描系统字体', op = 'refresh_fonts' } }
    local shown_zh = #zh_opts - 2
    if wezterm.GLOBAL.show_all_zh_fonts then
      table.insert(font_buttons, { text = '收起中文字体', op = 'toggle_all_zh_fonts' })
    elseif total_zh > shown_zh then
      table.insert(font_buttons, { text = '展开全部中文字体 (' .. total_zh .. ')', op = 'toggle_all_zh_fonts' })
    end
    table.insert(looks, { kind = 'buttons', label = '', buttons = font_buttons })
  end
  table.insert(sections, { title = '外观', rows = looks })

  local s, err
  if python() then
    s, err = ai_settings_call(window, nil, { 'settings' })
    if s and s.default_base_url == nil then
      -- 自己放的旧版 ~/.wezterm-ai/snip_ai.py（12-04 晚以前的）只认 DeepSeek，没有接口地址这些设置
      s, err = nil, AI_DIR .. '/snip_ai.py 是旧版，改不了接口地址和模型。删掉它（或换成新版）就会用程序自带的那份'
    end
  else
    err = wezterm.python_missing_hint or '没有找到 Python 3，AI 功能要用它'
  end
  if s then
    -- 任意 OpenAI 兼容接口：地址、模型、key 三项都能改，没改的用程序自带的默认值（261204）
    local key_note
    if s.key_source == 'own' then
      key_note = '现在用的是你自己的 key（' .. s.key .. '）'
    elseif s.key_source == 'default' then
      key_note = '现在用的是程序自带的 key（' .. s.key .. '），可以换成自己的'
    elseif s.default_base_url ~= '' and s.base_url ~= s.default_base_url then
      key_note = '换了接口地址，要填这家的 key（程序自带的 key 只给默认接口用）'
    else
      key_note = '还没有 key'
    end
    local rows = {
      { kind = 'input', label = '接口地址（Base URL）', op = 'base_url', value = s.base_url,
        placeholder = '例如 https://api.deepseek.com，Enter 保存',
        note = 'OpenAI 兼容的接口，填各家文档里的 base_url（多数到 /v1 为止）。默认 ' .. s.default_base_url },
      { kind = 'input', label = '模型', op = 'model', value = s.model,
        placeholder = '例如 deepseek-flash、gpt-4o-mini，Enter 保存',
        -- 默认模型只跟默认地址配套，换了地址就不提它
        note = ALT_NAME .. '+S 和 AI 栏提问时用。' .. ((s.default_base_url == '' or s.base_url == s.default_base_url)
          and ('默认 ' .. s.default_model) or '填这家的模型名，不知道的话填好 key 后点“看看有哪些模型”') },
    }
    local models = wezterm.GLOBAL.sidebar_models
    if models and #models > 0 then
      local opts = {}
      for i, m in ipairs(models) do
        if i > 40 then break end
        table.insert(opts, { label = m, value = m })
      end
      table.insert(rows, { kind = 'choice', label = '这家能用的模型（点一下就换）', op = 'model', value = s.model,
        options = opts, note = #models > 40 and ('共 ' .. #models .. ' 个，只列前 40 个；别的直接在上面填') or nil })
    end
    table.insert(rows, { kind = 'input', label = 'API Key', op = 'key', secret = true,
      placeholder = '粘贴 API Key，Enter 保存', note = key_note })
    -- 按钮一个个 insert：写成 { a, cond and b or nil, c } 中间会空出一格，json_encode 转不了这种表
    local buttons = { { text = '测试连接', op = 'test' } }
    if not (models and #models > 0) then
      table.insert(buttons, { text = '看看有哪些模型', op = 'models' })
    end
    if s.customized then
      table.insert(buttons, { text = '恢复默认', op = 'ai_reset' })
    end
    table.insert(rows, { kind = 'buttons', label = '',
      note = '每一项按 Enter 单独保存，保存后自动测一次连接。自己的设置存在 ' .. s.env_file,
      buttons = buttons })
    local section = { title = 'AI（' .. (s.service ~= '' and s.service or '没设接口') .. '）', rows = rows }
    if not s.has_key or s.model == '' or s.base_url == '' then
      -- 还用不了：放在最上面（AI 栏的“打开设置”点过来，一眼就看到）
      table.insert(sections, 1, section)
    else
      table.insert(sections, section)
    end
  else
    table.insert(sections, { title = 'AI', rows = {
      { kind = 'info', label = python() and '读不到 AI 设置' or '还用不了', text = tostring(err) },
    } })
  end

  local rows = {}
  if session.waiting() then
    table.insert(rows, { kind = 'buttons', label = '重启', note = '正在等窗格空闲后重启',
      buttons = { { text = '取消重启', op = 'restart_cancel', primary = true } } })
  else
    local busy = session.busy()
    if #busy == 0 then
      table.insert(rows, { kind = 'buttons', label = '重启', note = session.restart_note(),
        buttons = { { text = '重启', op = 'restart', value = 'now', primary = true } } })
    else
      table.insert(rows, { kind = 'buttons', label = '重启',
        note = session.restart_note() .. '。有 ' .. #busy .. ' 个窗格在忙',
        buttons = {
          { text = '空闲时重启', op = 'restart', value = 'wait', primary = true },
          { text = '现在就重启', op = 'restart', value = 'now', danger = true },
        } })
      local jumps = {}
      for _, b in ipairs(busy) do
        table.insert(jumps, { text = b.label, op = 'jump', value = tostring(b.pane_id) })
      end
      table.insert(rows, { kind = 'buttons', label = '在忙的窗格（点一下跳过去）', buttons = jumps })
    end
  end
  local _, previous = session.previous()
  if previous then
    table.insert(rows, { kind = 'buttons', label = '恢复窗口', note = previous,
      buttons = { { text = '恢复', op = 'restore' } } })
  end
  table.insert(sections, { title = '会话', rows = rows })

  if wezterm.using_builtin_config then
    table.insert(sections, { title = '配置文件', rows = {
      { kind = 'buttons', label = '内置配置',
        note = '现在用的是程序带的配置。设置页里没有的项，可以写在自己的 ~/.wezterm.lua 里：'
          .. '它先载入内置配置，你只写要改的几行，保存后自动生效',
        buttons = { { text = '建一份自己的配置', op = 'make_config' } } },
    } })
  elseif wezterm.config_file then
    table.insert(sections, { title = '配置文件', rows = {
      { kind = 'buttons', label = '自己的配置',
        note = wezterm.config_file .. '。字号就写在它的 config.font_size 那一行，改完保存自动生效',
        buttons = { { text = '打开', op = 'open_config' } } },
    } })
  end

  table.insert(sections, { title = '快捷键', rows = {
    { kind = 'info', text = (settings_keys_text()) },
  } })
  return { sections = sections }
end

wezterm.on('sidebar-settings', function(window, pane, request)
  local okj, req = pcall(wezterm.json_parse, request or '')
  if not (okj and type(req) == 'table') then
    req = {}
  end
  local op, value = req.op or 'state', req.value or ''
  local msg, is_err, value_taken
  -- taken：填的值已经存下了（框里清空），即使 ok 是 false，例如 key 存好了但还缺模型
  local function done(ok, text, taken)
    msg, is_err, value_taken = text, not ok, taken
  end
  local prefs = read_prefs()
  if op == 'theme' then
    if value ~= prefs.theme then
      local name = value
      for _, t in ipairs(THEMES) do
        if t.id == value then name = t.name end
      end
      local ok, e = save_pref('theme', value)
      done(ok, ok and ('已换成 ' .. name) or ('主题没换成：' .. tostring(e)))
    end
  elseif op == 'mode' then
    if value ~= prefs.mode then
      local ok, e = save_pref('mode', value)
      done(ok, ok and '已换好' or ('没换成：' .. tostring(e)))
    end
  elseif op == 'font_size' then
    local n = tonumber(value)
    if n and n >= 6 and n <= 72 and n ~= (file_font_size() or config.font_size) then
      local ok, e = save_font_size(n)
      done(ok, ok and ('字号已换成 ' .. value .. '，写进了 ' .. CONFIG_FILE) or ('没换成：' .. tostring(e)))
    end
  elseif op == 'opacity' then
    local on = value == 'on'
    if on ~= prefs.opacity then
      local ok, e = save_pref('opacity', on)
      done(ok, ok and (on and '已打开半透明' or '已关掉半透明') or ('没换成：' .. tostring(e)))
    end
  elseif op == 'font_en' then
    if IS_MAC and value ~= '' and value ~= prefs.font_en then
      local _, sys_map = load_mac_system_fonts(false)
      if value == 'auto' or value == 'bundled' or sys_map[value] then
        local ok, e = save_pref('font_en', value)
        local label = value == 'auto' and '自动（优先 Hack）'
          or (value == 'bundled' and 'Maple Mono（内置）' or value)
        done(ok, ok and ('英文字体已换成 ' .. label) or ('没换成：' .. tostring(e)))
      else
        done(false, '系统里找不到字体：' .. value)
      end
    end
  elseif op == 'font_zh' then
    if IS_MAC and value ~= '' and value ~= prefs.font_zh then
      local _, sys_map = load_mac_system_fonts(false)
      if value == 'auto' or value == 'bundled' or sys_map[value] then
        local ok, e = save_pref('font_zh', value)
        local label = value == 'auto' and '自动（优先苹方）'
          or (value == 'bundled' and 'Maple Mono（内置）'
            or (sys_map[value] and sys_map[value].localized_name or value))
        done(ok, ok and ('中文字体已换成 ' .. label) or ('没换成：' .. tostring(e)))
      else
        done(false, '系统里找不到字体：' .. value)
      end
    end
  elseif op == 'refresh_fonts' then
    if IS_MAC then
      local sys_list = load_mac_system_fonts(true)
      local mono_n, zh_n = 0, 0
      for _, info in ipairs(sys_list) do
        if info.monospace then mono_n = mono_n + 1 end
        if info.chinese then zh_n = zh_n + 1 end
      end
      done(true, '已扫描 macOS 系统字体：共 ' .. #sys_list .. ' 个（等宽 ' .. mono_n .. ' 个、中文 ' .. zh_n .. ' 个）')
    end
  elseif op == 'toggle_all_zh_fonts' then
    wezterm.GLOBAL.show_all_zh_fonts = not wezterm.GLOBAL.show_all_zh_fonts
    done(true, '')
  elseif op == 'make_config' then
    local path = wezterm.home_dir .. '/.wezterm.lua'
    local template = builtin_fn('user_config_template')()
    if file_exists(path) then
      done(false, path .. ' 已经有了，没动它')
    elseif not template then
      done(false, '这个版本的程序不能替你建配置文件')
    else
      local f = io.open(path, 'wb')
      if f then
        f:write(template)
        f:close()
        wezterm.reload_configuration()
        done(true, '建好了：' .. path .. '。在里面改，保存后自动生效')
      else
        done(false, '写不进 ' .. path)
      end
    end
  elseif op == 'open_config' then
    if wezterm.config_file then
      wezterm.open_with(wezterm.config_file)
    end
  elseif op == 'models' then
    local r, e = ai_settings_call(window, nil, { 'models' })
    if r then
      wezterm.GLOBAL.sidebar_models = r.models
      done(true, #r.models > 0 and ('这家接口有 ' .. #r.models .. ' 个模型，点一下就换')
        or '这家接口没有列出模型，直接在“模型”里填名字')
    else
      done(false, '查不到模型列表：' .. tostring(e))
    end
  elseif op == 'base_url' or op == 'model' or op == 'ai_reset' then
    local args, what
    if op == 'ai_reset' then
      args, what = { 'set', '--reset' }, '已恢复默认'
    elseif op == 'base_url' then
      args, what = { 'set', '--base-url', value }, '接口地址已保存'
    else
      args, what = { 'set', '--model', value }, '模型已换成 ' .. value
    end
    if op ~= 'model' then
      wezterm.GLOBAL.sidebar_models = nil   -- 换了接口，上一家的模型列表不算数了
    end
    local r, e = ai_settings_call(window, nil, args)
    done(ai_save_message(r, e, what))
  elseif op == 'key' then
    -- 新 Key 写进临时文件交给 snip_ai.py（它读完就删），不放在命令行参数里
    local tmp = AI_DIR .. '/newkey-' .. os.time() .. '-' .. math.random(100000, 999999) .. '.txt'
    make_dir(AI_DIR)   -- 第一次填 key 时还没有这个目录
    local f = io.open(tmp, 'w')
    if not f then
      done(false, '没保存：写不进临时文件 ' .. tmp)
    else
      f:write(value)
      f:close()
      local r, e = ai_settings_call(window, nil, { 'set', '--api-key-file', tmp })
      os.remove(tmp)   -- snip_ai.py 没走到读文件那一步就出错时，这里补删
      done(ai_save_message(r, e, 'API Key 已保存' .. (r and ('（' .. tostring(r.key) .. '）') or '')))
    end
  elseif op == 'test' then
    local r, e = ai_settings_call(window, nil, { 'test' })
    if not r then
      done(false, '连接失败：' .. tostring(e))
    else
      local bad = {}
      if not r.model_ok then table.insert(bad, '模型 ' .. r.model) end
      if not r.analyze_ok and r.analyze_model ~= r.model then
        table.insert(bad, '分析常用命令用的模型 ' .. r.analyze_model)
      end
      done(#bad == 0, string.format('连接正常，用了 %.1f 秒，API Key（%s）能用', r.ms / 1000, r.key)
        .. (#bad > 0 and ('；但这家接口没有' .. table.concat(bad, '、') .. '，请换一个') or ''))
    end
  elseif op == 'restart' then
    if value == 'wait' then
      session.start_waiting()
      done(true, '等窗格都空闲了自动重启；这里可以取消')
    else
      session.restart_now(window)
      done(true, '正在重启…')
    end
  elseif op == 'restart_cancel' then
    session.cancel_wait()
    done(true, '不等了，不重启')
  elseif op == 'restore' then
    session.restore_previous(window)
    done(true, '已恢复上次的窗口')
  elseif op == 'jump' then
    session.jump_to(tonumber(value))
  end
  local state = settings_state(window)
  state.message = msg
  state.error = is_err or false
  state.taken = value_taken
  return wezterm.json_encode(state)
end)

-- 自动保存挂在 update-status 上：它在窗口有动静（有输出、切换焦点、标题变了）之后触发，
-- 最多每秒一次；距上次保存满 5 分钟就存。窗口都安静时不触发，那时也没有新东西要存
session.tick = function()
  local g = wezterm.GLOBAL
  local now = os.time()
  -- 从外面要求重启（261129）：会话目录里出现 restart.request，就和设置菜单里选“等它们都空闲了自动重启”
  -- 一样（标签栏右边显示 ⟳，设置菜单里可以取消）。给没法按键的时候用，比如 Claude Code 装完新版以后替你重启：
  --   touch ~/.wezterm-session/restart.request
  -- 挂在 update-status 上，窗口有动静时一两秒内就会看到；文件看到就删，已经在等了就不再开一轮
  local request = SESSION_DIR .. '/restart.request'
  if read_text(request) then
    os.remove(request)
    if not g.restart_wait_since then
      start_waiting()
    end
  end
  if not g.session_saved_at then
    g.session_saved_at = now   -- 启动后第一次保存在 5 分钟后
  elseif now - g.session_saved_at >= SAVE_EVERY then
    save_session('auto')
  end
end

wezterm.on('update-status', function(window, pane)
  session.tick(window, pane)
  -- 窗口在不在前台，给标签的“做完了你看过没有”用（第 9 节）；焦点变化的事件之外这里也记一下，
  -- 重新加载配置以后不用等下一次切换焦点
  wezterm.GLOBAL['focused_' .. tostring(window:window_id())] = window:is_focused()
end)

-- =================================================
-- 6. 快捷键 (Keybindings)
-- =================================================
-- 智能关闭（SSH→DetachDomain，本地→CloseTab）：Windows 的 Ctrl+Shift+W / Ctrl+F4、macOS 的 Cmd+W 共用
local smart_close = wezterm.action_callback(function(window, pane)
  local domain = pane:get_domain_name()
  if domain ~= 'local' then
    window:perform_action(act.DetachDomain { DomainName = domain }, pane)
  else
    window:perform_action(act.CloseCurrentTab { confirm = false }, pane)
  end
end)

config.keys = {
  -- 字母键一律用 phys:（物理键位）：大写锁定时字母键产生的是 'S' 而不是 's'，
  -- 按字符匹配会失效；物理键位不受 Caps Lock 和输入法影响（2026-10-21）

  -- -----------------------------------------------
  -- 【启动器】
  -- -----------------------------------------------
  -- Alt + M: 全功能启动器（模糊搜索 + SSH Domains + WSL）
  {
    key = 'phys:M',
    mods = 'ALT',
    action = act.ShowLauncherArgs {
      flags = 'FUZZY|LAUNCH_MENU_ITEMS|DOMAINS',
    },
  },

  -- Alt + S: 命令面板统一入口（搜命令库 / 问 AI / 浏览分组），详见 5.5 节
  { key = 'phys:S', mods = 'ALT', action = wezterm.action_callback(open_command_panel_action) },

  -- Ctrl + Shift + ,: 在右侧侧边栏打开设置（主题、AI、重启），再按一次收起；和点侧边栏的齿轮一样，详见 5.6 节（261203）。
  -- 和 Windows Terminal 的 Ctrl+, 打开设置同一个位置，按 261113 的规矩，WezTerm 自己的操作加 Shift
  { key = 'phys:Comma', mods = 'CTRL|SHIFT', action = wezterm.action_callback(function(window, pane)
    open_settings(window, pane)
  end) },

  -- -----------------------------------------------
  -- 【标签操作】
  -- -----------------------------------------------
  -- 关闭标签和常见终端（Windows Terminal、GNOME Terminal）一样加 Shift（261113）：
  -- 不带 Shift 的 Ctrl+W 交给程序，bash 和 Claude Code 里是删前一个词。
  -- 新建标签 261202 起改成 Ctrl+T（像浏览器），Ctrl+Shift+T 也照样能用。
  -- 代价：bash 的 Ctrl+T（交换两个字符）、Claude Code 的 Ctrl+T（显示任务清单）收不到了。
  -- Ctrl + T / Ctrl + Shift + T: 新建标签
  { key = 'phys:T', mods = 'CTRL', action = act.SpawnTab 'CurrentPaneDomain' },
  { key = 'phys:T', mods = 'CTRL|SHIFT', action = act.SpawnTab 'CurrentPaneDomain' },

  -- Ctrl + B: 显示/隐藏右侧侧边栏（261202，自编译版的 ToggleFileSidebar，和标签栏右上角的开关一样）。
  -- 代价：bash 的 Ctrl+B（光标左移一格，方向键照样能用）、Claude Code 的 Ctrl+B（把正在跑的命令转到后台）收不到了。
  -- 官方版没有这个动作，换回官方版时删掉这一行
  { key = 'phys:B', mods = 'CTRL', action = act.ToggleFileSidebar },

  -- Ctrl + Shift + W / Ctrl + F4: 智能关闭（SSH→DetachDomain，本地→CloseTab）
  { key = 'phys:W', mods = 'CTRL|SHIFT', action = smart_close },
  { key = 'F4', mods = 'CTRL', action = smart_close },

  -- Ctrl + Q: 只关闭当前窗口（见上面的 close_current_window）
  { key = 'phys:Q', mods = 'CTRL', action = wezterm.action_callback(close_current_window) },

  -- 标签顺序切换，和 Firefox 一样循环：最后一个再按 Ctrl+Tab 回到第一个（ActivateTabRelative 自带循环）
  { key = 'Tab',   mods = 'CTRL',       action = act.ActivateTabRelative(1)  },
  { key = 'Tab',   mods = 'CTRL|SHIFT', action = act.ActivateTabRelative(-1) },

  -- -----------------------------------------------
  -- 【复制粘贴】
  -- -----------------------------------------------
  { key = 'phys:C', mods = 'CTRL|SHIFT', action = act.CopyTo 'Clipboard' },
  { key = 'phys:V', mods = 'CTRL|SHIFT', action = act.PasteFrom 'Clipboard' },
  -- Ctrl+V 直接粘贴（符合 Windows 习惯）
  -- 注意：bash 的 Ctrl+V「字面输入下一个键」（quoted-insert）会被覆盖，
  -- 如需该功能，请改用 Ctrl+Shift+V 之外的方式或临时解绑
  { key = 'phys:V', mods = 'CTRL', action = act.PasteFrom 'Clipboard' },

  -- -----------------------------------------------
  -- 【窗格操作 / Pane】
  -- -----------------------------------------------
  -- Alt + 方向键：切换窗格
  { key = 'LeftArrow',  mods = 'ALT', action = act.ActivatePaneDirection 'Left'  },
  { key = 'RightArrow', mods = 'ALT', action = act.ActivatePaneDirection 'Right' },
  { key = 'UpArrow',    mods = 'ALT', action = act.ActivatePaneDirection 'Up'    },
  { key = 'DownArrow',  mods = 'ALT', action = act.ActivatePaneDirection 'Down'  },

  -- Alt + Shift + 方向键：向该方向分割新窗格（各占 50%）
  { key = 'LeftArrow',  mods = 'ALT|SHIFT', action = act.SplitPane { direction = 'Left',  size = { Percent = 50 } } },
  { key = 'RightArrow', mods = 'ALT|SHIFT', action = act.SplitPane { direction = 'Right', size = { Percent = 50 } } },
  { key = 'UpArrow',    mods = 'ALT|SHIFT', action = act.SplitPane { direction = 'Up',    size = { Percent = 50 } } },
  { key = 'DownArrow',  mods = 'ALT|SHIFT', action = act.SplitPane { direction = 'Down',  size = { Percent = 50 } } },

  -- Alt + X: 关闭当前窗格
  { key = 'phys:X', mods = 'ALT', action = act.CloseCurrentPane { confirm = false } },

  -- -----------------------------------------------
  -- 【字体缩放】
  -- -----------------------------------------------
  { key = '=', mods = 'CTRL', action = act.IncreaseFontSize },
  { key = '-', mods = 'CTRL', action = act.DecreaseFontSize },
  { key = '0', mods = 'CTRL', action = act.ResetFontSize },

  -- -----------------------------------------------
  -- 【撤销：Ctrl+_ 交给终端里的程序】（261113）
  -- -----------------------------------------------
  -- Ctrl+_（美式键盘按 Ctrl+Shift+-）是命令行通用的撤销键：bash/zsh（readline）、
  -- Claude Code 输入框、Emacs 都认。WezTerm 默认把它绑成“缩小字体”，按了程序收不到。
  -- 这里取消这几条默认绑定，让按键原样传给程序；缩小字体照旧用上面的 Ctrl+-。
  { key = '_', mods = 'CTRL',       action = act.DisableDefaultAssignment },
  { key = '_', mods = 'SHIFT|CTRL', action = act.DisableDefaultAssignment },
  { key = '-', mods = 'SHIFT|CTRL', action = act.DisableDefaultAssignment },

  -- 大写锁定时按 Ctrl+W，字符匹配得到的是 'W'，会命中 WezTerm 默认的“CTRL W 关闭标签”。
  -- 取消这一条，大写锁定时也照样传给程序。Ctrl+T 261202 起就是新建标签（物理键位，先匹配到上面），
  -- 不用再取消。Ctrl+Shift+W 先按物理键位匹配到上面【标签操作】里的绑定，不受影响。
  { key = 'W', mods = 'CTRL', action = act.DisableDefaultAssignment },
}

-- -----------------------------------------------
-- 【macOS：Cmd 系列】（261203）
-- -----------------------------------------------
-- 上面是按 Windows 习惯写的 Ctrl 系列。macOS 上改用 Cmd，Ctrl 键原样交给终端里的程序
-- （zsh 的 Ctrl+B 左移、Ctrl+V 字面输入、Ctrl+Q 暂存当前行，Claude Code 的 Ctrl+B、Ctrl+T 都能用了）：
--   Cmd+T 新建标签   Cmd+W 智能关闭标签   Cmd+Shift+W 关闭当前窗口   Cmd+Q 退出（系统默认）
--   Cmd+B 侧边栏     Cmd+, 设置           Cmd+C / Cmd+V 复制粘贴      Cmd+= / Cmd+- / Cmd+0 字号
--   Cmd+Option+方向键 切换窗格            Cmd+Option+Shift+方向键 分割窗格
--   （Option+方向键在 macOS 上是按词移动，所以窗格操作加上 Cmd）
-- 其余照旧：Option+S 命令面板、Option+M 启动器、Option+X 关窗格、Ctrl+Tab 切换标签，
-- 以及 WezTerm 自带的 Cmd+1…9、Cmd+Shift+[ ]、Cmd+F 搜索、Cmd+K 清屏。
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
-- 7. 鼠标设置 (Mouse Bindings)
-- =================================================
-- 滚轮只滚动当前标签的内容，不切换标签（261109）。
-- 官方默认在标签栏上滚滚轮会切换标签；关掉后，自编译版把标签栏上的滚轮转给下面的窗格，
-- 效果和在内容区滚一样（官方版关掉后标签栏上滚轮什么都不做）。切换标签用 Ctrl+Tab。
config.mouse_wheel_scrolls_tabs = false

config.mouse_bindings = {
  -- Right Click Paste (符合 Windows 习惯)
  {
    event = { Down = { streak = 1, button = 'Right' } },
    mods = 'NONE',
    action = act.PasteFrom 'Clipboard',
  },
  -- 选中即复制
  {
    event = { Up = { streak = 1, button = 'Left' } },
    mods = 'NONE',
    action = act.CompleteSelection 'Clipboard',
  },
}

-- =================================================
-- 8. 窗口框架 (Window Frame)
-- =================================================
-- 标签栏外观仿 Firefox（261109）：标签是浮在栏中间的圆角卡片，没有分隔线；
-- 卡片形状写在自编译版的 fancy_tab_bar.rs 里，这里只管字体和颜色；颜色跟着第 3 节选中的主题和深浅色（UI）。
-- 字号和终端出厂字号一样是 13（261214 起；以前 13.5）：标签栏高度跟着它算（字高的 1.75 倍），
-- 侧边栏的字比它小一号（file_sidebar_font_size 没设时按它的 8/9 算），macOS 的红绿灯要和它对齐，改前在两个平台都看一下。
-- 标签用常规字重，和 Firefox 一样，字体和终端一样用 Maple Mono NF CN（261211 起；之前是 JetBrains Mono）。
-- Maple 的中文一个字 1.2 个字号宽（雅黑、苹方是 1 个），标题里的中文会比以前松一点
local TAB_BAR_BG = UI.bar
config.window_frame = {
  font_size = DEFAULT_FONT_SIZE,
  font = build_window_frame_font(),
  active_titlebar_bg = TAB_BAR_BG,
  inactive_titlebar_bg = TAB_BAR_BG,
  active_titlebar_fg = UI.title_fg,
  inactive_titlebar_fg = UI.title_fg_inactive,
  -- 右上角最小化/最大化/关闭按钮。官方版在 Windows 上不读这几项（只给 Linux 的 Wayland 标题栏用），
  -- 按钮是纯白线条、悬停半透明白底、关闭悬停纯红；自编译版（261109）改成读这里，
  -- 悬停和「+」按钮同一个颜色，关闭悬停用 Windows 11 的红 #c42b1c（写在源码里）
  button_bg = TAB_BAR_BG,   -- 没用到：按钮平时透明，跟着标签栏底色
  button_fg = UI.button_fg,
  button_hover_bg = UI.button_hover_bg,
  button_hover_fg = UI.button_hover_fg,
}

-- 只写 tab_bar：终端本身的颜色由 color_scheme 决定，colors 里写了的键会盖过它
config.colors = {
  tab_bar = {
    background = TAB_BAR_BG,
    -- 当前标签
    active_tab = { bg_color = UI.active_bg, fg_color = UI.active_fg },
    -- 其他标签：Tokyo Night 没有底色、只是字暗一些，鼠标移上去才显出卡片；Termius Dark 是灰蓝卡片
    inactive_tab = { bg_color = UI.inactive_bg, fg_color = UI.inactive_fg },
    inactive_tab_hover = { bg_color = UI.hover_bg, fg_color = UI.hover_fg },
    -- 标签之间的分隔竖线：自编译版的卡片不画它；设成底色是为了官方版里也看不见
    inactive_tab_edge = TAB_BAR_BG,
    -- 「+」按钮和齿轮按钮（齿轮用同一组颜色，见 5.6 节）
    new_tab = { bg_color = TAB_BAR_BG, fg_color = UI.plus_fg },
    new_tab_hover = { bg_color = UI.button_hover_bg, fg_color = UI.button_hover_fg },
  },
}


-- =================================================
-- 9. 标签样式 (Tab Format) - 智能图标 + 进程识别
-- =================================================
-- 按进程文件名精确查表（261103）。不能在完整路径里找子串：
-- C:\Program Files\Git\usr\bin\bash.exe 同时含 git、bash、sh，pairs 顺序又不固定，图标会随机出错
-- 图标用 wezterm.nerdfonts 的名字引用（261109）：以前直接写图标字符，编辑时被替换成了空格，
-- 大部分标签前面只剩一个空白。WezTerm 自带 Nerd Font 符号字体，不用另装
local nf = wezterm.nerdfonts
local PROCESS_ICONS = {
  claude     = '✦',
  nvim       = nf.custom_neovim,
  vim        = nf.custom_vim,
  ssh        = nf.md_ssh,
  git        = nf.dev_git,
  pwsh       = nf.md_powershell,
  powershell = nf.md_powershell,
  python     = nf.dev_python,
  node       = nf.dev_nodejs_small,
  npm        = nf.dev_npm,
  cargo      = nf.dev_rust,
  rust       = nf.dev_rust,
  wsl        = nf.dev_linux,
  bash       = nf.dev_terminal,
  sh         = nf.dev_terminal,
}

PROCESS_ICONS.rustc = PROCESS_ICONS.rust
PROCESS_ICONS['rust-analyzer'] = PROCESS_ICONS.rust
PROCESS_ICONS.python3 = PROCESS_ICONS.python

-- 标题开头是不是程序自己放的状态图标：一个非 ASCII、非中日韩文字的字符，后面跟空格。
-- Claude Code 是 ✳（空闲）和 ◐◓◑◒、⠂⠐ 之类（干活中），pi 是 π；有它就不再加进程图标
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

-- 标题最多显示多少列（中文算 2 列），超出的截掉并加 …，和浏览器标签一样宽度有上限。
-- 标签栏放不下时，自编译版先从最宽的标签裁起，短标题不动，裁过的同样以 … 结尾、不压住 ×
local TAB_TITLE_MAX_COLS = 28
local function fit_title(s)
  if wezterm.column_width(s) <= TAB_TITLE_MAX_COLS then
    return s
  end
  return wezterm.truncate_right(s, TAB_TITLE_MAX_COLS - 1) .. '…'
end

-- 文件夹名，去掉开头的日期（研究项目都叫 260101_xxx 这样），主目录写成 ~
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

-- 窗格的当前目录来自 ~/.bashrc 里的 OSC 7；还没上报过就是 nil
local function pane_folder(pane)
  local cwd = pane.current_working_dir
  if type(cwd) ~= 'userdata' or not cwd.file_path or cwd.file_path == '' then
    return nil
  end
  return folder_label(cwd.file_path)
end

-- 程序自己没设标题时，WezTerm 拿进程文件名当标题（bash.exe），几个标签都一样，分不出谁是谁。
-- 这时改显示当前文件夹名（261109）；Git Bash 默认提示符设的「MINGW64:/d/xxx」也算
local function is_shell_title(title)
  return (SHELL_PROCS[proc_base(title)] and not title:find(' ', 1, true))
    or title:match('^MINGW%d%d:') or title:match('^MSYS:')
end

-- pi 的标题是「π - 会话名 - 文件夹名」，没起会话名时是「π - 文件夹名」（见 pi 源码
-- interactive-mode.js 的 setTitle）。去掉横线：有会话名只留会话名，没有就留去掉日期的文件夹名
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
    return tab.tab_title   -- 自己改过名的标签原样显示
  end
  local title = pane.title
  if is_shell_title(title) then
    return pane_folder(pane) or title
  end
  return pi_title(title) or title
end

-- 程序自己报的状态（OSC 7501，261128）
-- Claude Code、pi 启动时问终端认不认识 OSC 7501。自编译版（261128 起）回答“认识”以后，
-- 它们把自己的状态报上来，WezTerm 记在窗格的用户变量里：
--   program_status  idle 空闲、working 在干活、blocked 等你、done 做完了、error 出错；空字符串是已清除
--   program_app     claude-code、pi……
--   program_kind    等你什么：permission 批准、question 回答、auth 登录
--   program_msg     一句说明，比如 trust this folder
-- 标签前面的图标照方案一（Y3S 项目 docs/design/终端状态图标-5种方案.html）：每个程序用自己的字符，
-- 颜色和动画表示状态。官方版、旧的自编译版不回答探测，这些变量一直是空的，照原来的方式显示
-- （Claude Code 自己在标题前放 ✳、◐◑）。探测被回答以后，Claude Code 就不再往标题里放这些了。
-- Codex 0.158 不报 7501，只认它标题里闪的「[ ! ] Action Required」，算等你批准
local STATUS_APPS = {
  -- Claude Code 输入框上方那个转圈，来回放。✳ 有彩色 emoji 的写法：不加 U+FE0E（要文字样式），
  -- WezTerm 会拿 emoji 字体把它画成绿色，不管设的什么颜色
  ['claude-code'] = { glyph = '✳\u{FE0E}', color = '#d97757',
                      frames = { '·', '✢', '✳\u{FE0E}', '✶', '✻', '✽', '✻', '✶', '✳\u{FE0E}', '✢' } },
  pi = { glyph = 'π', color = '#a497ff',
         frames = { '⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏' } },
  codex = { glyph = '❯', color = IS_DARK and '#e6e6ea' or '#3a3a3c' },
}
local STATUS_OTHER = { glyph = '●', color = IS_DARK and '#a9b1d6' or '#5f6678' }   -- 别的程序报的 7501
local STATUS_COLOR = IS_DARK
  and { blocked = '#ff9f0a', blocked_dim = '#8a5a17', done = '#30d158', error = '#ff453a' }
  or { blocked = '#e07b00', blocked_dim = '#f2c98a', done = '#1f9d48', error = '#d70015' }
-- 转圈每一帧多少毫秒。自编译版在有标签干活、等你的时候，每 120 毫秒重画一次标签栏
local STATUS_FRAME_MS = 120
local STATUS_BLINK_MS = 700   -- 等你时一明一暗
-- ! ? ✕ 放在哪：false 紧跟图标（标签栏挤的时候标签从末尾裁，放在名字后面会被裁掉）；
-- true 放在名字后面（方案页上的样子）
local STATUS_MARK_AFTER_TITLE = false

local function now_ms()
  return tonumber(wezterm.time.now():format('%s%3f')) or 0
end

-- 做完了的标签，窗口在前台时你切到它看过一次，就当空闲：“做完了”只提醒没看过的（和 herdr 一样）。
-- 看没看过记在 GLOBAL 里，重新加载配置也还在；状态一变就重新算
local function seen_key(pane_id)
  return 'status_seen_' .. tostring(pane_id)
end

wezterm.on('user-var-changed', function(window, pane, name, value)
  if name == 'program_status' then
    wezterm.GLOBAL[seen_key(pane:pane_id())] = false
  end
end)

-- 哪个窗口在前台。format-tab-title 里不能调 gui_window_for_mux_window（它是异步的，会报
-- attempt to yield from outside a coroutine），所以在焦点变化时记下来
wezterm.on('window-focus-changed', function(window, pane)
  wezterm.GLOBAL['focused_' .. tostring(window:window_id())] = window:is_focused()
end)

-- 窗格现在报的状态；没报过 7501 的返回 nil
local function program_status(tab, pane)
  local vars = pane.user_vars or {}
  local state = vars.program_status
  if not state or state == '' then
    return nil
  end
  -- 程序崩了、没来得及清除：标题已经变回 shell 的（bash.exe、MINGW64:/d/…），就不再算在干活、等你。
  -- 不看前台进程：Claude Code 跑 hook、Bash 工具时前台进程就是 bash，它其实还在干活
  if (state == 'working' or state == 'blocked') and is_shell_title(pane.title or '') then
    return nil
  end
  if state == 'done' then
    local key = seen_key(pane.pane_id)
    if wezterm.GLOBAL[key] then
      state = 'idle'
    elseif tab.is_active and wezterm.GLOBAL['focused_' .. tostring(tab.window_id)] then
      wezterm.GLOBAL[key] = true
      state = 'idle'
    end
  end
  return { state = state, app = vars.program_app or '', kind = vars.program_kind or '' }
end

-- Codex 不报 7501：标题是「[ ! ] Action Required」（和「[ . ]」来回闪）时是等你批准，别的时候只显示它的字符
local function codex_status(pane)
  local title = pane.title or ''
  if title:match('^%[ [!.] %] Action Required') then
    return { state = 'blocked', app = 'codex', kind = 'permission' }
  end
  if pane.domain_name == 'local' and proc_base(pane.foreground_process_name) == 'codex' then
    return { state = 'plain', app = 'codex' }
  end
end

-- 图标的字符和颜色，名字后面要不要加 ! ? ✕
local function status_icon(st)
  local app = STATUS_APPS[st.app] or STATUS_OTHER
  local glyph, color, mark, mark_color = app.glyph, app.color, nil, nil
  local blink_on = (now_ms() // STATUS_BLINK_MS) % 2 == 0
  if st.state == 'working' then
    if app.frames then
      glyph = app.frames[(now_ms() // STATUS_FRAME_MS) % #app.frames + 1]
    elseif not blink_on then
      color = UI.title_fg_inactive
    end
  elseif st.state == 'blocked' then
    color = blink_on and STATUS_COLOR.blocked or STATUS_COLOR.blocked_dim
    mark, mark_color = (st.kind == 'question') and '?' or '!', STATUS_COLOR.blocked
  elseif st.state == 'done' then
    color = STATUS_COLOR.done
  elseif st.state == 'error' then
    color, mark, mark_color = STATUS_COLOR.error, '✕', STATUS_COLOR.error
  elseif st.state == 'idle' then
    color = UI.title_fg_inactive
  end
  return glyph, color, mark, mark_color
end

local function status_tab_title(tab, pane_obj, st, hover)
  local title = display_title(tab, pane_obj)
  if st.app == 'codex' then
    title = (title:gsub('^%[ [!.] %] Action Required ?|? ?', ''))
  elseif has_status_icon(title) then
    title = (title:gsub('^[^ ]+ ', '', 1))   -- 图标自己画，去掉标题里程序放的（pi 的 π）
  end
  if title == '' then
    title = pane_obj.title
  end
  local glyph, color, mark, mark_color = status_icon(st)
  -- 名字用标签自己的字色。fancy 标签栏里 ResetAttributes 回不到它，要明写
  local ui = UI
  local title_fg = tab.is_active and ui.active_fg or (hover and ui.hover_fg or ui.inactive_fg)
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

-- 标签只显示「图标 标题」，不显示序号（261109，仿 Firefox）；关闭按钮 × 由标签栏自己画
-- fancy 标签栏不认 Intensity（粗细），所以不再按激活与否设粗体，激活标签靠卡片底色区分
-- 前后不再补空格：卡片自带内边距，多出的空格只会让标题更早被截断
wezterm.on('format-tab-title', function(tab, tabs, panes, cfg, hover, max_width)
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
    icon = nf.md_ssh   -- SSH 域的窗格拿不到进程名
  else
    icon = PROCESS_ICONS[proc_base(pane_obj.foreground_process_name)] or nf.dev_terminal
  end
  -- Claude Code 有时进程名是 node.exe，标题里带 claude 时也当它。
  -- 看程序自己设的标题，不看换上去的文件夹名：文件夹名带 claude 的 bash 标签不算
  if pane_obj.title:lower():find('claude', 1, true) then
    icon = '✦'
  end
  return icon .. ' ' .. title
end)


-- =================================================
-- 10. 窗口尺寸 & 默认 Workspace
-- =================================================
-- 新窗口占主屏宽的 62%、高的 60% 左右（作者在 3840×2400 的屏上用的就是这个比例），按字号换算成行列数。
-- 屏幕大小不能在配置加载时问（macOS 上会卡死，见第 3 节 system_is_dark 前的说明），
-- 所以开第一个窗口时（gui-startup）问一次，记在 GLOBAL 里；这之前、没记下时是 120×32。
-- 字的大小按宽 0.6 个字号、高 1.25 个字号估算（以前按 JetBrains Mono 定的；261211 换成 Maple Mono NF CN，
-- 两者一格一样宽、行高一样，这个估算不用改）；字号的点数按屏幕的 dpi 换成像素
local function window_cells()
  local scr = wezterm.GLOBAL.main_screen
  if not scr then
    return 120, 32
  end
  local px = config.font_size * scr.dpi / 72
  local cols = math.floor(scr.width * 0.62 / (px * 0.6))
  local rows = math.floor((scr.height * 0.60 - px * 2.2) / (px * 1.25))
  return math.max(90, math.min(cols, 200)), math.max(26, math.min(rows, 60))
end
config.initial_cols, config.initial_rows = window_cells()

-- 记下主屏的大小；和记过的不一样返回 true
local function remember_screen()
  local ok, screens = pcall(function() return wezterm.gui.screens() end)
  local main = ok and screens and screens.main
  if not (main and main.width and main.width > 0) then
    return false
  end
  local s = { width = main.width, height = main.height, dpi = main.effective_dpi or 96 }
  local old = wezterm.GLOBAL.main_screen
  wezterm.GLOBAL.main_screen = s
  return not old or old.width ~= s.width or old.height ~= s.height or old.dpi ~= s.dpi
end

-- 新窗口在鼠标所在的位置打开（261110）：以光标为中心，放在光标所在那块屏幕上，
-- 不超出屏幕、不压住任务栏；开始菜单、任务栏、文件夹右键菜单、Ctrl+Shift+N 开的窗口都是这样。
-- 拖出来的标签、wezterm start --position 指定了位置的窗口不受影响。
-- 自编译版新加的配置项，官方版和旧版不认识，用 pcall 跳过。
pcall(function() config.new_window_at_mouse_cursor = true end)

-- 默认工作区直接命名为 'main'：首个窗口会创建在这里
config.default_workspace = 'main'

wezterm.on('gui-startup', function(cmd)
  -- 设置里点了“重启”：照重启前的样子恢复所有窗口（第 5.7 节），这时不再开默认窗口
  local changed = remember_screen()
  if changed then
    -- 之后新开的窗口也照这个大小：配置重新算一次行列数
    wezterm.time.call_after(0.5, function() wezterm.reload_configuration() end)
  end
  if session.restore_pending() then
    return
  end
  local cols, rows = window_cells()
  local args = cmd or {}
  args.width = args.width or cols
  args.height = args.height or rows
  wezterm.mux.spawn_window(args)
end)

-- =================================================
-- 11. 超链接规则 (Hyperlink Rules)
-- =================================================
-- 🚀 性能优化：合并多语言文件路径为单条正则
-- 原来 5 条分开匹配 → 现在 1 条统一匹配，每行输出的正则扫描次数减少 ~60%
config.hyperlink_rules = wezterm.default_hyperlink_rules()

-- 合并：Rust / Python / Lua / TS / JS / JSX / TSX 文件路径 → VS Code
table.insert(config.hyperlink_rules, {
  regex = [==[[\w.\-/\\]+\.(rs|py|lua|ts|tsx|js|jsx):(\d+)]==],
  format = 'vscode://file/$0',
})

-- 相对路径格式（./src/foo.rs）→ 直接作为路径（相对路径跳转受限，仅供参考）
table.insert(config.hyperlink_rules, {
  regex = [[\b(\.{1,2}/[\w.\-/\\]+\.\w+)\b]],
  format = '$1',
})

return config
