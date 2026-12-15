"""WezTerm 指令面板與側邊欄的 AI 後端（任意 OpenAI 相容介面，預設 OpenAI）。

用法：
  python snip_ai.py ask --env linux|gitbash|pwsh [--cwd PATH] QUERY
      自然語言 → 候選命令，stdout 輸出 JSON：{"ok": true, "commands": [{"cmd", "desc", "danger"}]}
  python snip_ai.py analyze
      分析本機 bash 歷史 + 面板使用記錄，生成 ~/.wezterm-ai/snippets_ai.lua（AI 分組）
  python snip_ai.py chat --req FILE
      側邊欄 AI 檢視的多輪對話（261202）：FILE 是 WezTerm 寫的 JSON（問題、之前的對話、當前窗格環境），讀後刪除；
      stdout 輸出 JSON：{"ok": true, "reply": "...", "commands": [{"cmd", "desc", "danger"}]}
  python snip_ai.py models | test
      設定頁用：列出現在那家服務的模型、測試連線（261215 起服務由設定頁寫進 WezTerm 配置檔案，見下）
  python snip_ai.py legacy
      以前存在 .env 裡的設定（含 API Key），設定頁第一次開啟時把它搬進 WezTerm 配置檔案
  python snip_ai.py settings | set ...
      261204–261214 的設定頁用的（改 .env），留著給舊的配置

介面：OpenAI 格式（POST {base_url}/chat/completions，GET {base_url}/models），OpenAI、OpenRouter、
本機的 Ollama 等都能用；base_url 填到 /v1 這一級（各家檔案裡的 base_url）。
設定（261215 起）：WezTerm 設定檔（WEZTERM_CONFIG_FILE，沒有就 ~/.wezterm.lua）裡「AI 服務」那一段，
可以有好幾家，ai_service 是目前使用的那家：
  local ai_service = 'OpenAI'
  local ai_services = {
    { name = 'OpenAI', base_url = 'https://api.openai.com/v1', model = 'gpt-5.6-luna', api_key = 'sk-…' },
  }
這裡只認一家一行、值用引號括起來的寫法。設定檔裡沒有這一段時使用先前的：~/.wezterm-ai/.env
（AI_BASE_URL / AI_MODEL / AI_API_KEY / AI_ANALYZE_MODEL；~/.wezterm-ai/config.json
裡寫了 env_file 的，用那個 .env），沒設的項用同目錄 ai_defaults.json 里程式自帶的預設值。
只依賴 Python 標準庫（3.8 起）。

這是隨 WezTerm 程式一起發的版本（261204）：程式第一次用到時寫到資料目錄的 builtin/ 下，
~/.wezterm-ai/snip_ai.py 存在時側邊欄優先用那一份。
"""

import argparse
import collections
import json
import os
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

HOME = os.path.expanduser('~')
AI_DIR = os.path.join(HOME, '.wezterm-ai')
CONFIG_FILE = os.path.join(AI_DIR, 'config.json')
USAGE_FILE = os.path.join(AI_DIR, 'usage.jsonl')
AI_SNIPPETS_FILE = os.path.join(AI_DIR, 'snippets_ai.lua')
USER_SNIPPETS_FILE = os.path.join(HOME, '.wezterm_snippets.lua')

VALID_ENVS = {'linux', 'gitbash', 'pwsh', 'macos'}
IS_MAC = sys.platform == 'darwin'

# 傳送給 AI 前必須刪除的行：可能含金鑰、令牌、密碼
SECRET_RE = re.compile(
    r'(?i)(api[_-]?key|token|secret|passw|passwd|bearer|authorization|cookie|private[_-]?key'
    r'|sk-[a-z0-9]{16,}|ghp_[a-z0-9]{20,}|github_pat_|xox[bp]-|AKIA[0-9A-Z]{12,}'
    r'|^\s*export\s+\w+=|--password|\b(mysql|mysqldump|sshpass|psql)\b.*\s-p)'
)
IPV4_RE = re.compile(r'\b(?:\d{1,3}\.){3}\d{1,3}\b')
# 不是使用者手敲的雜訊：工具恢復 shell 選項留下的 set +o/shopt、部分輸入法殘留的 "Function Key N"
NOISE_RE = re.compile(r'^(set [+-]o \S+|shopt -[su] \S+|history( -[acrw])*)$|Function Key \d')


# 使用者自己的設定預設放 ~/.wezterm-ai/.env；想放別處（比如跟著專案走）就在 config.json 裡寫 env_file
DEFAULT_ENV_FILE = os.path.join(AI_DIR, '.env')
# 程式自帶的預設介面（隨 WezTerm 一起寫到這個指令碼旁邊）；使用者沒填的項用它
DEFAULTS_FILE = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'ai_defaults.json')
# 設定頁存的偏好，這裡只讀界面的語言
PREFS_FILE = os.environ.get('WEZTERM_THEME_FILE') or os.path.join(HOME, '.wezterm-theme.json')


def read_language():
    try:
        with open(PREFS_FILE, encoding='utf-8') as f:
            return json.load(f).get('language')
    except (OSError, ValueError, AttributeError):
        return None


# 界面的語言：en（預設）、zh-TW、zh-CN。側邊欄發來的請求裡帶著 lang 時用它的（cmd_chat）
LANG = read_language()


def T(en, tw, cn):
    return tw if LANG == 'zh-TW' else cn if LANG == 'zh-CN' else en


class SetupError(RuntimeError):
    """AI 還沒設好：返回的 JSON 帶 code = setup，WezTerm 看它決定要不要帶使用者去設定。"""


def no_key():
    return SetupError(T(
        'The AI needs an API key. Open the settings (the gear at the bottom of the sidebar), '
        'pick a service under “AI” and paste your key; it saves itself.',
        '還沒有設定 AI 的 API Key。開啟設定（側邊欄豎條最下面的齒輪），在“AI 服務”一欄選一家服務，'
        '填上 API Key，點別處就儲存。',
        '还没有设置 AI 的 API Key。打开设置（侧边栏竖条最下面的齿轮），在“AI 服务”一栏选一家服务，'
        '填上 API Key，点别处就保存。'))


def no_model():
    return SetupError(T(
        'No AI model is set. Open the settings and enter one under “AI”, or pick one from the list of models.',
        '還沒有填 AI 的模型名。開啟設定，在“AI 服務”一欄的“模型”裡填上，或在模型列表裡點一個。',
        '还没有填 AI 的模型名。打开设置，在“AI 服务”一栏的“模型”里填上，或在模型列表里点一个。'))


def no_url():
    return SetupError(T(
        'The AI service has no address. Open the settings and enter it under “AI”.',
        '還沒有填 AI 的介面地址。開啟設定，在“AI 服務”一欄的“地址”裡填上。',
        '还没有填 AI 的接口地址。打开设置，在“AI 服务”一栏的“地址”里填上。'))


# WezTerm 配置檔案裡“AI 服務”那一段（設定頁寫的，見開頭）
# 段的名字，後兩個是 261215 當天的版本寫的
AI_BLOCK_NAMES = ('AI services', 'AI 服務', 'AI 服务')
LUA_STR = r'''(?:'((?:[^'\\\r\n]|\\.)*)'|"((?:[^"\\\r\n]|\\.)*)")'''
LUA_ESCAPES = {'n': '\n', 'r': '\r', 't': '\t', '\\': '\\', "'": "'", '"': '"'}
# 設定項 → .env 裡的名稱
ENV_KEYS = {'api_key': ('AI_API_KEY',), 'base_url': ('AI_BASE_URL',),
            'model': ('AI_MODEL',), 'analyze_model': ('AI_ANALYZE_MODEL',)}


class ApiError(RuntimeError):
    """介面返回了 HTTP 錯誤：code 是狀態碼，body 是返回的正文（判斷要不要換個引數重試用）。"""

    def __init__(self, code, body):
        hint = {
            401: T(' (the API key is wrong or no longer valid)', '（API Key 不對或已失效）', '（API Key 不对或已失效）'),
            403: T(' (this key is not allowed to)', '（這個 key 沒有許可權）', '（这个 key 没有权限）'),
            404: T(' (wrong address or model name)', '（介面地址或模型名不對）', '（接口地址或模型名不对）'),
            429: T(' (too many requests, or out of credit)', '（太頻繁或額度用完了）', '（太频繁或额度用完了）'),
        }.get(code, '')
        super().__init__(f'HTTP {code}{hint}: {error_text(body)}')
        self.code = code
        self.body = body


def error_text(body):
    """介面報錯的正文縮成一行給人看：OpenAI 格式的 {"error": {"message": ...}} 只取那句話，別的壓掉換行、截短。"""
    try:
        data = json.loads(body)
        err = data.get('error') if isinstance(data, dict) else None
        msg = err.get('message') if isinstance(err, dict) else (err if isinstance(err, str) else None)
        if not msg and isinstance(data, dict):
            msg = data.get('message') or data.get('detail')
        if isinstance(msg, str) and msg.strip():
            body = msg
    except ValueError:
        pass
    text = ' '.join(str(body).split())
    return text[:160] + '…' if len(text) > 160 else text


def read_env_file(path):
    """讀 KEY=VALUE 格式的 .env：忽略空行和 # 註釋，值兩邊的引號去掉。"""
    vals = {}
    with open(path, encoding='utf-8') as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith('#') or '=' not in line:
                continue
            k, v = line.split('=', 1)
            vals[k.strip()] = v.strip().strip('"\'')
    return vals


def read_defaults():
    try:
        with open(DEFAULTS_FILE, encoding='utf-8') as f:
            d = json.load(f)
    except (OSError, ValueError):
        return {}
    return {k: str(d.get(k) or '').strip() for k in ('base_url', 'model', 'analyze_model', 'api_key')}


def norm_url(url):
    """去掉兩邊空白和結尾的 /；把整段 .../chat/completions 粘進來的也截到 base_url。"""
    url = url.strip().rstrip('/')
    for tail in ('/chat/completions', '/completions'):
        if url.endswith(tail):
            url = url[:-len(tail)].rstrip('/')
    return url


def read_own_settings():
    """使用者自己設的項（.env 和 config.json 裡的），沒設的不在裡面。"""
    cfg = {}
    if os.path.exists(CONFIG_FILE):
        with open(CONFIG_FILE, encoding='utf-8') as f:
            cfg = json.load(f)
    own = {k: str(cfg[k]) for k in ENV_KEYS if cfg.get(k)}
    env_file = cfg.get('env_file') or DEFAULT_ENV_FILE
    if os.path.exists(env_file):
        env = read_env_file(env_file)
        for key, names in ENV_KEYS.items():
            for name in names:
                if env.get(name):
                    own[key] = env[name]
                    break
    return own


def wezterm_config_file():
    """WezTerm 用的配置檔案：WezTerm 執行的程式都帶著 WEZTERM_CONFIG_FILE；沒有時（用內建配置）是 ~/.wezterm.lua。"""
    path = os.environ.get('WEZTERM_CONFIG_FILE') or ''
    if path and os.path.isfile(path):
        return path
    return os.path.join(HOME, '.wezterm.lua')


def lua_unquote(m, first=1):
    """LUA_STR 匹配到的字串的值；first 是 LUA_STR 的第一個分組在整個正則裡的序號。"""
    raw = m.group(first) if m.group(first) is not None else m.group(first + 1)
    return re.sub(r'\\(.)', lambda e: LUA_ESCAPES.get(e.group(1), e.group(1)), raw)


def read_lua_services():
    """配置檔案裡“AI 服務”那一段：返回 (現在用的那家的名字, [各家])；沒有這一段時是 None。"""
    try:
        with open(wezterm_config_file(), encoding='utf-8') as f:
            text = f.read()
    except OSError:
        return None
    for name in AI_BLOCK_NAMES:
        start = text.find('-- >>> ' + name)
        end = text.find('-- <<< ' + name, start) if start >= 0 else -1
        if end >= 0:
            break
    else:
        return None
    block = text[start:end]
    m = re.search(r'\bai_service\s*=\s*' + LUA_STR, block)
    active = lua_unquote(m) if m else ''
    services = []
    body = block[block.find('ai_services'):] if 'ai_services' in block else ''
    for item in re.finditer(r'\{([^{}]*)\}', body):
        fields = {f.group(1): lua_unquote(f, 2)
                  for f in re.finditer(r'\b(\w+)\s*=\s*' + LUA_STR, item.group(1))}
        if fields.get('name'):
            services.append(fields)
    return active, services


def load_lua_config(require_key):
    """配置檔案裡有“AI 服務”那一段時，按它要用的設定；沒有這一段時是 None。"""
    found = read_lua_services()
    if found is None:
        return None
    active, services = found
    svc = next((s for s in services if s['name'] == active), services[0] if services else None)
    if svc is None:
        if require_key:
            raise no_key()
        svc = {}
    model = (svc.get('model') or '').strip()
    key = (svc.get('api_key') or '').strip()
    cfg = {'base_url': norm_url(svc.get('base_url') or ''), 'on_default': False, 'model': model,
           'analyze_model': (svc.get('analyze_model') or '').strip() or model,
           'api_key': key, 'key_source': 'own' if key else '', 'name': svc.get('name', '')}
    if require_key:
        if not cfg['base_url']:
            raise no_url()
        if not key:
            raise no_key()
        if not model:
            raise no_model()
    return cfg


def load_config(require_key=True):
    """要用的設定：WezTerm 配置檔案裡“AI 服務”那一段（261215 起）；沒有這一段時用以前的 .env，
    .env 裡沒設的用 ai_defaults.json。預設的 API Key 只配預設的介面地址：使用者換了地址又沒填 key，
    就當沒有 key，不把預設 key 發到別家。"""
    cfg = load_lua_config(require_key)
    if cfg is not None:
        return cfg
    own = read_own_settings()
    d = read_defaults()
    base_url = norm_url(own.get('base_url') or d.get('base_url') or '')
    on_default = bool(d.get('base_url')) and base_url == norm_url(d['base_url'])
    cfg = {'base_url': base_url, 'on_default': on_default}
    cfg['model'] = own.get('model') or (d.get('model', '') if on_default else '')
    cfg['analyze_model'] = (own.get('analyze_model') or (d.get('analyze_model', '') if on_default else '')
                            or cfg['model'])
    if own.get('api_key'):
        cfg['api_key'], cfg['key_source'] = own['api_key'], 'own'
    elif on_default and d.get('api_key'):
        cfg['api_key'], cfg['key_source'] = d['api_key'], 'default'
    else:
        cfg['api_key'], cfg['key_source'] = '', ''
    if require_key:
        if not cfg['base_url']:
            raise no_url()
        if not cfg['api_key']:
            raise no_key()
        if not cfg['model']:
            raise no_model()
    return cfg


def service_name(cfg):
    """給人看的介面名稱，例如 api.openai.com。"""
    return urllib.parse.urlparse(cfg['base_url']).netloc or cfg['base_url']


def local_time_text():
    """本機時區和現在的時間，給 AI 理解“今天”“最近一小時”。"""
    t = time.localtime()
    off = -(time.altzone if t.tm_isdst > 0 and time.daylight else time.timezone)
    sign = '+' if off >= 0 else '-'
    off = abs(off)
    name = time.tzname[1 if t.tm_isdst > 0 else 0]
    return f'UTC{sign}{off // 3600:02d}:{off % 3600 // 60:02d}（{name}），現在是 {time.strftime("%Y-%m-%d %H:%M", t)}'


def api_request(cfg, path, body=None, timeout=15):
    """GET（body 為 None）或 POST JSON 到 base_url + path，返回解析好的 JSON。"""
    data = None if body is None else json.dumps(body).encode('utf-8')
    headers = {'Authorization': 'Bearer ' + cfg['api_key']}
    if data is not None:
        headers['Content-Type'] = 'application/json'
    req = urllib.request.Request(cfg['base_url'].rstrip('/') + path, data, headers)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return json.load(r)
    except urllib.error.HTTPError as e:
        raise ApiError(e.code, e.read()[:2000].decode('utf-8', 'replace')) from None
    except urllib.error.URLError as e:
        raise RuntimeError(T('Network error: ', '網路錯誤：', '网络错误：') + f'{e.reason} ({cfg["base_url"]})') from None
    except ValueError:
        raise RuntimeError(cfg['base_url'] + path + T(
            ' did not return JSON. Is the address right? It should end with /v1',
            ' 返回的不是 JSON，介面地址可能填錯了（要填到 /v1 這一級）',
            ' 返回的不是 JSON，接口地址可能填错了（要填到 /v1 这一级）')) from None


def post_chat(cfg, body, timeout):
    """POST /chat/completions。各家對可選引數的支援不一樣：被以 400 拒絕時，按報錯去掉或換掉那個引數再試。"""
    body = dict(body)
    for _ in range(4):
        try:
            return api_request(cfg, '/chat/completions', body, timeout)
        except ApiError as e:
            if e.code not in (400, 422):
                raise
            low = e.body.lower()
            if 'max_tokens' in body and 'max_completion_tokens' in low:
                body['max_completion_tokens'] = body.pop('max_tokens')   # OpenAI 的推理模型
            elif 'reasoning_effort' in body and 'reasoning' in low:
                body.pop('reasoning_effort')                             # 不是推理模型
            elif 'response_format' in body and ('response_format' in low or 'json' in low):
                body.pop('response_format')                              # 不支援 JSON 模式，靠提示詞
            else:
                raise
    raise RuntimeError(T('The service keeps refusing the parameters of the request', '介面一直拒絕這次請求的引數', '接口一直拒绝这次请求的参数'))


def parse_reply(content):
    """模型回的 JSON：有的模型會包一層 ```json 程式碼塊，或者前後帶幾句話，取出中間那個物件。"""
    try:
        return json.loads(content)
    except ValueError:
        pass
    m = re.search(r'\{.*\}', content, re.S)
    if m:
        return json.loads(m.group(0))
    raise ValueError(T('no JSON object found', '找不到 JSON 物件', '找不到 JSON 对象'))


def chat(cfg, model, system, user, max_tokens, effort, timeout, history=()):
    """history：之前的對話（[{'role': 'user'|'assistant', 'content': ...}]），放在 system 和這次的 user 之間。"""
    body = {
        'model': model,
        'messages': [{'role': 'system', 'content': system}, *history, {'role': 'user', 'content': user}],
        'response_format': {'type': 'json_object'},
        'max_tokens': max_tokens,
        'reasoning_effort': effort,
    }
    # 模型偶爾返回空內容或壞掉的 JSON（261106 實測“檢視記憶體佔用最高的 5 個程序”約 1/4 的機率），自動重試一次
    for attempt in (1, 2):
        data = post_chat(cfg, body, timeout)
        try:
            choice = data['choices'][0]
            content = choice['message'].get('content') or ''
        except (KeyError, IndexError, TypeError):
            raise RuntimeError(T('Unexpected answer, not in the OpenAI format? ', '介面返回的格式不對（不是 OpenAI 格式？）：',
                                 '接口返回的格式不对（不是 OpenAI 格式？）：')
                               + json.dumps(data, ensure_ascii=False)[:200]) from None
        try:
            return parse_reply(content)
        except ValueError as e:
            err = (T('The AI did not return valid JSON', 'AI 返回的不是有效 JSON', 'AI 返回的不是有效 JSON')
                   + f' (finish_reason={choice.get("finish_reason")}, {len(content)}): {e}')
            print(f'#{attempt}: {err}', file=sys.stderr)
    raise RuntimeError(err)


# ---------------------------------------------------------------- ask

ASK_SYSTEM = """你是終端命令助手。使用者用自然語言描述想做的事，你給出可以直接貼上到當前終端執行的命令。
下面的【環境資訊】是從使用者當前終端窗格實時採集的，務必據此選擇命令：
- 系統/發行版決定包管理器和服務管理方式（apt/dnf/pkg/nix…、systemd 與否）。
- Windows 本機預設是 Git Bash：給 bash 寫法，優先用 bash 和 GNU 工具，按【環境資訊】裡“本機 bash 的寫法”選擇；只有窗格本身是 PowerShell 時才給 PowerShell 語法。
- macOS 本機：給 zsh/bash 寫法，用 macOS 自帶的 BSD 命令和 Homebrew，按【環境資訊】裡的 macOS 寫法選擇。
- 當前使用者是 root 時不要加 sudo；非 root 需要提權時加 sudo。
- 優先使用環境裡已安裝的工具；需要的工具沒裝時，先給使用已有工具的替代寫法，再給安裝命令。
- 【螢幕最近輸出】能看出使用者剛才在做什麼、遇到什麼報錯；問題和它相關時，結合報錯給出解決命令。
- 【使用者收藏的命令】裡有合適的，優先採用使用者的寫法。
- 使用者本機時區 {tz}：“今天”“最近一小時”等時間按這個時區理解；改時區、寫定時任務、查日誌時間時注意【環境資訊】裡的時區說明。

【環境資訊】
{env}

要求：
- 給 2~5 個候選，最常用、最穩妥的放第一個。寧缺毋濫：和問題不直接相關的命令不要拿來湊數。
- cmd 是單行命令（多步用 && 連線）；需要使用者填寫的部分用 <尖括號> 佔位，如 <容器名>。
- desc 的語言跟隨使用者提問（英文用英文、繁體中文用繁體中文、簡體中文用簡體中文）。一句話說明作用和關鍵參數，中文不超過 40 字。
- danger：會刪除資料、覆蓋檔案、停服務、重啟、改許可權、清理映象等不可逆操作時為 true。
- 只輸出 JSON：{{"commands":[{{"cmd":"...","desc":"...","danger":false}}]}}"""

# 前臺是 TUI 程式時追加的規則：答案要能直接輸入到這個程式裡
ASK_TUI_RULES = """
【當前在 TUI 程式裡提問】使用者按快捷鍵時，窗格前臺執行的是 {label}，不是 shell 提示符。你給的 cmd 會被填進這個程式的輸入框（不會自動回車），所以：
- 先判斷使用者要的是“這個程式自己的操作”（切模型、壓縮上下文、恢復會話、許可權、設定、退出等），還是“在這個程式裡跑一條 shell 命令”（查檔案、git、埠、程序等）。
- 程式自己的操作：給它的斜槓命令或輸入寫法，例如 /model。
- shell 命令：{shell_rule}
- 只能靠快捷鍵完成的操作（如 Shift+Tab、Esc、Ctrl+O）：cmd 寫成以 # 開頭的說明，例如 "# 快捷鍵：Shift+Tab 切換許可權模式"；這類條目不會被髮送，只提示使用者。
- 不確定程式是否支援某條斜槓命令時，參考【螢幕最近輸出】裡的提示（很多程式會顯示 "/ commands"、"! bash" 之類），寧可給 /help 也不要編造。
{guide}"""

TUI_GUIDE = {
    'claude': """Claude Code（Anthropic 的命令列程式設計助手）：
- 常用斜槓命令：/help /clear /compact [保留重點] /model /config /resume /context /cost /usage /status /init /memory /mcp /agents /hooks /permissions /add-dir /review /export /rewind /doctor /login /logout /exit；以輸入 / 後彈出的列表為準。
- 以 ! 開頭直接執行 shell 命令（本機是 Git Bash，規則同上面的本機 bash 環境）；@檔案路徑 引用檔案。
- 快捷鍵：Shift+Tab 切換許可權模式（預設/自動接受/計劃…），Esc 中斷，連按兩次 Esc 回退到之前的訊息，Ctrl+O 檢視詳細記錄，Ctrl+C 兩次退出。
- 使用者也可以直接用自然語言讓 Claude 做事；適合時可以給一條寫好的提示詞作為 cmd（不以 / 或 ! 開頭）。""",
    'codex': """OpenAI Codex CLI：
- 常用斜槓命令：/model /approvals /new /resume /init /compact /diff /mention /status /review /mcp /quit；以輸入 / 後彈出的列表為準。
- 以 ! 開頭執行本地 shell 命令（Windows 上由 Codex 選擇的 shell 執行，優先給跨 shell 通用的命令，如 git、Windows 自帶命令）。
- 也可以直接用自然語言下達任務，適合時給一條寫好的提示詞作為 cmd。""",
    'pi': """pi（pi-coding-agent 命令列程式設計助手）：
- 螢幕底部提示“/ commands · ! bash”：/ 開頭是程式命令，! 開頭執行 bash 命令（本機 Git Bash）。
- 常見命令如 /model /settings /resume /new /compact /export /hotkeys，以輸入 / 後的列表為準；Esc 中斷，Ctrl+C 清空、Ctrl+D 退出，Ctrl+O 顯示完整幫助。
- 也可以直接用自然語言下達任務。""",
    'gemini': """Gemini CLI：/ 開頭是程式命令（/help /chat /memory /tools /mcp /stats /quit 等），! 開頭執行 shell 命令，@ 引用檔案。""",
    'opencode': """opencode：/ 開頭是程式命令（/help /models /sessions /new /compact /share 等），! 開頭執行 shell 命令。""",
    'vim': """Vim/Neovim：cmd 寫成在普通模式下要輸入的內容，Ex 命令以 : 開頭（如 :%s/舊/新/g、:w、:set number），搜尋以 / 開頭。
如果使用者當前可能在插入模式，在 desc 裡提醒先按 Esc。不要給 shell 命令；確實需要時用 :!命令 的寫法。""",
    'python': """Python 互動式直譯器（REPL）：cmd 寫成 Python 程式碼（單行；多步用 ; 連線），不要給 shell 命令；確實需要時用 import subprocess 或 os.system。
用 subprocess 讀 Windows 指令（ping、ipconfig、tasklist、wevtutil 等）的輸出時指定系統本地編碼（如 encoding='mbcs'），不要直接用 text=True：本機設了 PYTHONUTF8=1，text=True 會按 UTF-8 解碼成亂碼。""",
    'node': """Node.js REPL：cmd 寫成 JavaScript 程式碼（單行），REPL 命令以 . 開頭（.help .exit .load）。""",
    'sql': """資料庫命令列客戶端：根據程序名和螢幕判斷是 MySQL/MariaDB、PostgreSQL（psql）、SQLite、DuckDB、Redis 還是 MongoDB，
給對應的 SQL 或客戶端命令（psql 的 \\dt \\d 表名、sqlite3 的 .tables .schema、MySQL 的 SHOW TABLES; 等），SQL 語句以 ; 結尾。修改/刪除資料的語句 danger 為 true。""",
    'pager': """less/man 分頁器：只能按鍵操作。cmd 用 /關鍵詞 表示搜尋；翻頁、跳轉、退出等用以 # 開頭的快捷鍵說明（如 "# 快捷鍵：q 退出，G 跳到末尾"）。""",
    'monitor': """系統監視器（htop/btop/top）：基本靠按鍵操作，用以 # 開頭的快捷鍵說明（如 "# 快捷鍵：F6 選擇排序列，F9 結束程序"）；需要查詢時可在 desc 裡建議退出後用 shell 命令。""",
    'lazygit': """Git TUI（lazygit/gitui/tig）：主要靠按鍵操作，用以 # 開頭的快捷鍵說明；需要 git 命令時在 desc 裡說明要退出或在其他窗格執行。""",
    'filemgr': """終端檔案管理器（yazi/ranger/lf/nnn/mc）：主要靠按鍵操作，用以 # 開頭的快捷鍵說明；ranger/lf 可用 : 開頭的命令，yazi 用 : 或 ; 執行 shell 命令。""",
    'tmux': """tmux/zellij：前臺是終端複用器，裡面通常還是 shell。shell 命令照常給；tmux 自身操作用 # 開頭的快捷鍵說明（字首鍵預設 Ctrl+B）。""",
}

# 能用 shell 字首實測核對的 TUI：它們的 ! 命令在本機 Git Bash 裡執行
TUI_BASH_PREFIX = {'claude', 'pi'}


def describe_tui(ctx):
    tui = ctx.get('tui') or {}
    if not tui:
        return ''
    label = tui.get('label') or tui.get('id') or '未知程式'
    if tui.get('shell_prefix'):
        shell_rule = (f'以 {tui["shell_prefix"]} 開頭，例如 "{tui["shell_prefix"]} git status"；'
                      '命令本身要符合上面【環境資訊】裡的系統和 shell。')
    elif tui.get('id') == 'other':
        shell_rule = ('這個程式（' + label + '）不一定接受 shell 命令；如果使用者要的是 shell 命令，照常給出，'
                      '並在 desc 裡提醒“需要先退出當前程式或在另一個窗格執行”。')
    else:
        shell_rule = '這個程式裡一般不能直接執行 shell 命令，按下面的說明給出它自己的寫法。'
    guide = TUI_GUIDE.get(tui.get('id'), '')
    if tui.get('id') == 'other':
        guide = f'前臺程式是 {label}' + (f'，命令列：{redact_line(tui["argv"])}' if tui.get('argv') else '') + \
                '。結合螢幕內容判斷它接受什麼輸入。'
    text = ASK_TUI_RULES.format(label=label, shell_rule=shell_rule, guide=guide)
    if tui.get('chain'):
        text += f'\n- 程序鏈：{tui["chain"]}'
    return text


def redact_line(s):
    s = IPV4_RE.sub('<IP>', str(s))
    return '<已省略>' if SECRET_RE.search(s) else s

LOCAL_TOOLS = ['docker', 'wsl', 'winget', 'scoop', 'choco', 'git', 'gh', 'python', 'uv', 'node', 'npm', 'pnpm',
               'deno', 'cargo', 'rustup', 'go', 'java', 'mvn', 'cmake', 'rg', 'fd', 'jq', 'fzf', '7z', 'ffmpeg',
               'kubectl', 'ssh', 'curl', 'claude', 'code', 'ollama']
PROJECT_MARKERS = {
    'Cargo.toml': 'Rust/Cargo', 'package.json': 'Node.js', 'pnpm-lock.yaml': 'pnpm', 'pyproject.toml': 'Python',
    'requirements.txt': 'Python(pip)', 'uv.lock': 'uv', 'go.mod': 'Go', 'pom.xml': 'Maven',
    'build.gradle': 'Gradle', 'CMakeLists.txt': 'CMake', 'Makefile': 'Make', 'Dockerfile': 'Docker',
    'docker-compose.yml': 'Docker Compose', 'compose.yaml': 'Docker Compose', 'flake.nix': 'Nix',
}


# 本機 bash 下逐個實測的常見 Linux 命令（Git for Windows 只帶了精簡版 MSYS2）
LINUX_COMMANDS = [
    'ls', 'cat', 'grep', 'sed', 'awk', 'find', 'xargs', 'sort', 'uniq', 'wc', 'head', 'tail', 'cut', 'tr', 'diff',
    'du', 'df', 'stat', 'file', 'tree', 'less', 'vim', 'nano', 'tar', 'gzip', 'xz', 'zstd', 'unzip', 'zip', '7z',
    'curl', 'wget', 'ssh', 'scp', 'rsync', 'ping', 'nslookup', 'dig', 'traceroute', 'nc', 'netstat', 'ss', 'ip',
    'ifconfig', 'ps', 'top', 'htop', 'free', 'uptime', 'kill', 'pkill', 'pgrep', 'killall', 'lsof', 'watch',
    'tmux', 'jq', 'base64', 'sha256sum', 'md5sum', 'xxd', 'bc', 'make', 'sudo', 'systemctl', 'journalctl',
    'crontab', 'uname', 'whoami', 'hostname', 'date', 'tee', 'realpath', 'cygpath', 'iconv', 'perl',
]
# bash 內建命令和關鍵字：不在 PATH 上也能用（261102 由 zsh 的清單改來，去掉 bash 沒有的 print、whence、noglob、nocorrect）
SHELL_BUILTINS = {
    'cd', 'echo', 'printf', 'export', 'source', '.', 'alias', 'type', 'which', 'test', '[', '[[',
    'read', 'kill', 'time', 'exec', 'eval', 'true', 'false', 'history', 'fc', 'jobs', 'fg', 'bg', 'pwd', 'set',
    'unset', 'local', 'for', 'while', 'until', 'if', 'then', 'else', 'elif', 'fi', 'do', 'done', 'case', 'esac',
    'function', 'return', 'exit', 'wait', 'ulimit', 'umask', 'command', 'builtin', 'shopt', 'bind', 'complete',
    'pushd', 'popd', 'dirs', 'let', 'declare', 'typeset', 'trap', 'shift', 'break', 'continue', '{', '}', '(', ')',
}
def find_git_root():
    """Git for Windows 的安裝目錄：預設的 Program Files，或者裝在使用者目錄（不用管理員許可權的裝法）。"""
    for root in (os.path.join(os.environ.get('ProgramFiles', r'C:\Program Files'), 'Git'),
                 os.path.join(os.environ.get('LOCALAPPDATA', ''), 'Programs', 'Git')):
        if os.path.isfile(os.path.join(root, 'bin', 'bash.exe')):
            return root
    return r'C:\Program Files\Git'


GIT_ROOT = find_git_root() if os.name == 'nt' else ''
# 找得到、但不能用的命令
FAKE_COMMANDS = {
    'sudo',      # Windows 11 自帶 sudo.exe，但預設沒有在設定裡開啟
    'python3',   # 微軟商店的空殼（WindowsApps\python3.exe），執行沒有輸出、返回 49
}

# 本機 bash 窗格的寫法（261106 起 bash 優先，規則和 ~/.claude/CLAUDE.md 的“命令列”一節一致）
LOCAL_BASH_RULES = [
    '- 本機 bash 的寫法，按優先順序選：',
    '  1. 先用 bash 和 GNU 工具。MSYS2 有 /proc：記憶體 grep -E "^(Mem|Swap)" /proc/meminfo（沒有 MemAvailable 這一項），'
    '開機時長 uptime，CPU 核數 nproc，CPU 型號 grep -m1 "model name" /proc/cpuinfo，程序列表 ps -W（包括 Windows 程序，'
    '但只有 PID 和路徑，沒有 CPU、記憶體佔用；要按佔用排序用 tasklist 或 pwsh）',
    '  2. 再用 Windows 內建指令：tasklist、taskkill、netstat -ano、ipconfig、systeminfo。它們的中文輸出使用系統內碼表，'
    '接 grep、sort 等管線時注意編碼轉換；wevtutil 的文字輸出裡夾著空位元組（NUL），接 grep 時要寫 grep -a，'
    '否則只顯示 Binary file (standard input) matches；wmic 已經被 Windows 移除，不要用',
    "  3. 只有 Windows 專屬、沒有 POSIX 做法的操作（登錄檔、服務、計劃任務、WMI/CIM、網絡卡設定、事件日誌、ACL 等），"
    "才寫 pwsh -NoProfile -Command '...'。外層必須用單引號：放在雙引號裡，$_、$x 會先被 bash 展開；"
    'PowerShell 裡面的字串改用雙引號，如 @{n="MB";e={$_.WS/1MB}}。用 pwsh（PowerShell 7），不用 powershell。'
    'pwsh 的輸出接管線時同樣走系統內碼表，需注意編碼轉換',
]

PATHCONV_ON_RULES = [
    '- 設定了 MSYS_NO_PATHCONV=1：Windows 命令的開關一律單斜槓（taskkill /F /PID 123、tasklist /fi "imagename eq x.exe"），'
    '寫 //F 會報“無效語法”',
    '- 路徑：MSYS 工具（ls、grep、sed、find、tar、ssh、scp）認 /c/Users/... 和 C:/Users/...；'
    '原生 Windows 程式（python、node、git、curl、cargo、docker 等 .exe）只寫 C:/Users/...，'
    '/c/xx、/tmp、/dev/null 會原樣傳過去，被當成當前磁碟機代號下的路徑；作為引數傳給它們的空裝置寫 NUL（如 curl -o NUL）。'
    'bash 自己的重定向不受影響，照常寫 >/dev/null、2>&1，不要寫 >NUL',
]
PATHCONV_OFF_RULES = [
    '- 沒有設定 MSYS_NO_PATHCONV：Git Bash 會把以 / 開頭的引數當成路徑改寫，所以傳給 Windows 命令的開關要寫雙斜槓'
    '（taskkill //F //PID 123、tasklist //fi "imagename eq x.exe"），單斜槓會被改成 C:/Program Files/Git/F 這樣的路徑',
    '- 路徑：MSYS 工具（ls、grep、sed、find、tar、ssh、scp）認 /c/Users/... 和 C:/Users/...；'
    '原生 Windows 程式（python、node、git、curl 等 .exe）收到的 /c/xx、/tmp 引數會被自動轉成 Windows 路徑，'
    '但寫在 --opt=/c/xx 或引號拼接裡的不一定轉，給它們路徑時優先寫 C:/Users/...。bash 自己的重定向照常寫 >/dev/null、2>&1',
]
COMMON_BASH_RULES = [
    '- 傳給原生 Windows 程式的引數裡不要寫中文：curl -w 的標籤、PowerShell 的列名和輸出文字一律用英文。'
    '中文引數會按系統內碼表傳進去，輸出接到管道時變成亂碼',
    '- 不要用 chcp 65001 或 PowerShell 的 [Console]::OutputEncoding 把輸出改成 UTF-8：ping、wevtutil 會變成英文或仍輸出舊編碼，'
    '而且改動會留給之後的命令，那時再接 iconv 反而變成亂碼',
]
JP_RULE = ('- 服務因為所在地區拒絕訪問時（HTTP 451、restricted location、not available in your region，如幣安），'
           '在命令前加 jp 走日本節點，如 jp curl ...；jp 只對 curl、python、node、git 這類讀代理環境變數的程式有效')


def local_bash_rules(ctx):
    """本機 Git Bash 的寫法。按這臺電腦實際的情況給：有沒有 pwsh、有沒有 open、jp 這類自己裝的指令碼，
    窗格里設沒設 MSYS_NO_PATHCONV（Lua 配置在環境資訊裡報 msys_no_pathconv，沒報的按設了算）。"""
    rules = list(LOCAL_BASH_RULES)
    if not local_command_exists('pwsh'):
        rules = [r.replace('用 pwsh（PowerShell 7），不用 powershell。', '這臺電腦沒有 pwsh（PowerShell 7），用 powershell。')
                  .replace('pwsh -NoProfile', 'powershell -NoProfile').replace('pwsh 的輸出', 'powershell 的輸出')
                 for r in rules]
    rules += PATHCONV_ON_RULES if ctx.get('msys_no_pathconv', True) else PATHCONV_OFF_RULES
    rules += COMMON_BASH_RULES
    py = 'Python 用 python，不要用 python3（Windows 上常是微軟商店的空殼）'
    if local_command_exists('open'):
        opener = '開啟檔案、資料夾或網址用 open <路徑或網址>，不要用 start、explorer、Start-Process'
    else:
        slash = '/' if ctx.get('msys_no_pathconv', True) else '//'
        opener = (f'開啟當前資料夾用 explorer .；開啟別的檔案、資料夾或網址用 cmd {slash}c start "" "<路徑或網址>"'
                  '（路徑先用 cygpath -w 轉成 Windows 寫法）')
    rules.append('- ' + py + '；' + opener)
    if local_command_exists('jp'):
        rules.append(JP_RULE)
    return rules

# pwsh/powershell 的 -Command 引數放在雙引號裡：bash 會先展開裡面的 $_、$x，結尾的 \" 又會把引號轉義掉，
# 所以只接受單引號寫法
PWSH_DQ_RE = re.compile(r'(?i)(?:^|[\s(])(?:pwsh|powershell)(?:\.exe)?\s(?:[^"\']*?\s)?-(?:c|command)\s+"')


def pwsh_quote_problem(cmd):
    return bool(PWSH_DQ_RE.search(cmd))


_bashrc_names = None


def bashrc_names():
    """~/.bashrc 裡定義的 alias 和函式（ll、la 等），在窗格里和命令一樣能用。"""
    global _bashrc_names
    if _bashrc_names is None:
        _bashrc_names = set()
        try:
            with open(os.path.join(HOME, '.bashrc'), encoding='utf-8', errors='replace') as f:
                text = f.read()
        except OSError:
            text = ''
        _bashrc_names.update(re.findall(r'(?m)^\s*alias\s+([\w.-]+)=', text))
        _bashrc_names.update(re.findall(r'(?m)^\s*(?:function\s+)?([A-Za-z_][\w-]*)\s*\(\)\s*\{', text))
    return _bashrc_names


def command_kind(name):
    """按窗格里 PATH 的順序查詢命令（~/.bashrc 把 ucrt64 或 mingw64、usr/bin、~/bin 排在 Windows PATH 前面）。
    返回 'shell'（bash 內建、.bashrc 的 alias/函式）、'msys'（MSYS2 工具和 ~/bin 裡的 bash 指令碼，如 open、jp，
    認 /c/xx 這類路徑）、'native'（原生 Windows 程式，引數裡的 /dev/null、/tmp 會原樣傳過去）；
    找不到或不能用返回 None。"""
    if name in FAKE_COMMANDS:
        return None
    if name in SHELL_BUILTINS:
        return 'shell'
    dirs = [(os.path.join(GIT_ROOT, 'ucrt64', 'bin'), 'native'), (os.path.join(GIT_ROOT, 'mingw64', 'bin'), 'native'),
            (os.path.join(GIT_ROOT, 'usr', 'bin'), 'msys'), (os.path.join(HOME, 'bin'), 'msys')]
    dirs += [(d, 'native') for d in os.environ.get('PATH', '').split(os.pathsep) if d]
    for d, kind in dirs:
        base = os.path.join(d, name)
        if os.path.isfile(base + '.exe'):
            return kind
        # bash 只認無副檔名檔案或自動補 .exe，不認 PATHEXT 裡的 .com/.bat/.cmd（如 Windows 的 tree.com）；
        # 無副檔名的檔案是 shell 指令碼，由 bash 自己執行
        if os.path.isfile(base):
            return 'msys'
    # 只在 .bashrc 裡定義的（ll、la 這類 alias）；ls、grep 這種同名 alias 上面已經按檔案判斷過
    return 'shell' if name in bashrc_names() else None


def local_command_exists(name):
    return command_kind(name) is not None


def split_segments(cmd, keep_sep=False):
    """按 | && || ; & 和 $( 切分命令，引號裡的內容（如 pwsh -NoProfile -Command '... | Select-Object'）不切；
    2>&1、&>file 裡的 & 是重定向，不切。keep_sep=True 時分隔符也作為單獨的元素返回（偶數下標是命令段），
    ''.join() 能還原原命令。"""
    segs, cur, quote, i = [], [], None, 0
    while i < len(cmd):
        ch = cmd[i]
        if quote:
            if ch == '\\' and quote == '"' and i + 1 < len(cmd):
                cur.append(cmd[i:i + 2])
                i += 2
                continue
            if ch == quote:
                quote = None
            cur.append(ch)
        elif ch in '\'"':
            quote = ch
            cur.append(ch)
        elif ch == '&' and ((i > 0 and cmd[i - 1] in '<>') or cmd.startswith('&>', i)):
            cur.append(ch)
        elif ch in '|;&\n' or cmd.startswith('$(', i):
            segs.append(''.join(cur))
            cur = []
            n = 2 if cmd.startswith(('||', '&&', '$('), i) else 1
            if keep_sep:
                segs.append(cmd[i:i + n])
            i += n
            continue
        else:
            cur.append(ch)
        i += 1
    segs.append(''.join(cur))
    return segs


# 寫在程式前面的“外殼”：真正執行的是後面那個程式（jp 讓這一條命令走日本節點）
CMD_WRAPPERS = ('time', 'command', 'nohup', 'exec', 'jp')


def segment_program(seg):
    """一段命令裡真正執行的程式名；跳過 VAR=值 和 time、jp 這類外殼。變數、路徑、佔位符返回 None。"""
    tokens = seg.strip().lstrip('({').split()
    while tokens and (re.match(r'^\w+=', tokens[0]) or tokens[0] in CMD_WRAPPERS):
        tokens.pop(0)
    if not tokens:
        return None
    name = tokens[0].strip('\'"')
    if not name or name.startswith(('<', '$', '-', '#')) or '/' in name or '\\' in name:
        return None
    return name


def missing_commands(cmd):
    """取出命令裡每一段（管道、&&、;、$( )）的命令名，返回本機不存在的那些。"""
    missing = []
    for seg in split_segments(cmd):
        name = segment_program(seg)
        if name and not local_command_exists(name) and name not in missing:
            missing.append(name)
    return missing


# 作為引數的 /dev/null（前面不是 > 重定向）
DEVNULL_ARG_RE = re.compile(r'(^|[^\s>])(\s+)/dev/null(?=$|[\s;|&)])')


def fix_native_args(cmd):
    """原生 Windows 程式（curl、python、git…）引數裡的 /dev/null 換成 NUL。MSYS_NO_PATHCONV=1 下 /dev/null 會原樣
    傳過去，curl -o /dev/null 報 (23)。bash 自己的 >/dev/null 重定向不動，MSYS 工具（ls、grep…）的引數也不動。"""
    pieces = split_segments(cmd, keep_sep=True)
    for i in range(0, len(pieces), 2):
        name = segment_program(pieces[i])
        if name and command_kind(name) == 'native':
            pieces[i] = DEVNULL_ARG_RE.sub(r'\1\2NUL', pieces[i])
    return ''.join(pieces)


def redact(text):
    """螢幕內容傳送前脫敏：刪掉可能含金鑰的行，IP 換成 <IP>。"""
    out = []
    for line in text.splitlines():
        line = line.rstrip()
        if not line:
            continue
        if SECRET_RE.search(line):
            out.append('<該行可能含金鑰，已省略>')
            continue
        out.append(IPV4_RE.sub('<IP>', line)[:200])
    return out


def win_path(cwd):
    """OSC 7 上報的 cwd 可能是 /C:/xx、C:/xx 或 /c/xx，統一成 Windows 路徑。"""
    m = re.match(r'^/?([A-Za-z]):?(/.*)?$', cwd or '')
    if m:
        return f'{m.group(1).upper()}:{m.group(2) or "/"}'
    return cwd


def git_branch(path):
    p = os.path.abspath(path)
    while True:
        head = os.path.join(p, '.git', 'HEAD')
        if os.path.isfile(head):
            with open(head, encoding='utf-8', errors='replace') as f:
                ref = f.read().strip()
            return ref.rsplit('/', 1)[-1] if ref.startswith('ref:') else ref[:8]
        parent = os.path.dirname(p)
        if parent == p:
            return None
        p = parent


# macOS 本機（12-02 起）：自帶的是 BSD 工具，不是 GNU，也沒有 /proc
MAC_TOOLS = ['brew', 'git', 'gh', 'python3', 'uv', 'node', 'npm', 'pnpm', 'deno', 'cargo', 'rustup', 'go',
             'java', 'cmake', 'rg', 'fd', 'jq', 'fzf', 'ffmpeg', 'docker', 'kubectl', 'ssh', 'curl', 'claude',
             'code', 'ollama', 'gsed', 'gdate', 'coreutils']
MAC_RULES = [
    '- macOS 自帶的是 BSD 版命令，和 GNU/Linux 不一樣：sed -i 要寫成 sed -i \'\'；date 用 -v 加減時間（沒有 -d）；'
    'stat 用 -f 格式（沒有 -c）；沒有 /proc、free、ss、ip、systemctl、journalctl',
    '- 常用寫法：記憶體 vm_stat 和 sysctl -n hw.memsize；CPU sysctl -n machdep.cpu.brand_string、sysctl -n hw.ncpu；'
    '程序 ps aux、top -l 1 -n 10；監聽埠 lsof -nP -iTCP -sTCP:LISTEN；服務 launchctl list、brew services list；'
    '系統日誌 log show --last 10m；開啟檔案或網址 open；剪貼簿 pbcopy、pbpaste',
    '- 裝軟體用 Homebrew（brew install）；Python 用 python3（沒有 python 命令）',
]


def mac_which(name):
    """從 WezTerm 啟動時 PATH 可能不含 Homebrew，補上常見目錄再找。"""
    import shutil
    extra = ['/opt/homebrew/bin', '/usr/local/bin', os.path.join(HOME, '.cargo', 'bin'), os.path.join(HOME, '.local', 'bin')]
    path = os.pathsep.join([os.environ.get('PATH', '')] + extra)
    return shutil.which(name, path=path)


def describe_macos(ctx, lines):
    import platform
    proc = os.path.basename(ctx.get('process') or '').lower()
    shell = proc if proc in ('zsh', 'bash', 'sh', 'fish') else os.path.basename(os.environ.get('SHELL', 'zsh'))
    lines.append(f'- 位置：macOS 本機（macOS {platform.mac_ver()[0]}，{platform.machine()}），不是 Linux 伺服器，也不是 Windows')
    lines.append(f'- shell：{shell}' + ('（macOS 預設 shell）' if shell == 'zsh' else ''))
    lines += MAC_RULES
    if proc and not ctx.get('tui') and proc not in ('zsh', 'bash', 'sh', 'fish', '-zsh', 'login'):
        lines.append(f'- 注意：當前窗格前臺正在執行 {proc}，不是 shell 提示符')
    lines.append('- 已安裝的工具：' + ', '.join(t for t in MAC_TOOLS if mac_which(t)))
    lines.append(f'- 語言：LANG={os.environ.get("LANG", "未設定")}')
    describe_cwd(ctx, lines)


def describe_local(ctx, lines):
    import platform
    import shutil
    if ctx.get('env') == 'macos' or IS_MAC:
        describe_macos(ctx, lines)
        return
    build = sys.getwindowsversion().build
    proc = os.path.basename((ctx.get('process') or '').replace('\\', '/')).lower()
    if ctx.get('env') == 'pwsh':
        shell = 'PowerShell 7（pwsh），用 PowerShell 語法'
    else:
        shell = 'Git Bash（Git for Windows 自帶的 bash，MSYS2 執行時），這是本機預設 shell'
    lines.append(f'- 位置：Windows 本機（Windows {platform.release()} build {build}，x64），不是 Linux 伺服器')
    lines.append(f'- shell：{shell}')
    if ctx.get('env') != 'pwsh':
        have = [c for c in LINUX_COMMANDS if local_command_exists(c)]
        missing = [c for c in LINUX_COMMANDS if c not in have]
        lines.append('- 注意：這是 Git for Windows 精簡版 MSYS2，不是完整 Linux，很多 Linux 命令沒有')
        lines.append('- 已實測存在的常用命令：' + ' '.join(have))
        lines.append('- 已實測【不存在】的命令（絕對不要使用）：' + ' '.join(missing))
        lines += local_bash_rules(ctx)
    # 有 tui 時由 describe_tui 說明（這時 process 可能只是 TUI 臨時起的子程序，如 Claude Code 跑命令的 bash）
    if proc and not ctx.get('tui') and not proc.startswith(('bash', 'sh', 'pwsh', 'powershell')):
        lines.append(f'- 注意：當前窗格前臺正在執行 {proc}，不是 shell 提示符')
    lines.append('- 已安裝的工具：' + ', '.join(t for t in LOCAL_TOOLS if local_command_exists(t)))
    tz = '- 時區：' + local_time_text()
    if ctx.get('env') != 'pwsh':
        tz += ('。Git for Windows 沒有 zoneinfo，臨時換時區只能用 POSIX 寫法（如 TZ=UTC0、TZ=JST-9），'
               '不要寫 TZ=Asia/Taipei 這類名稱')
    lines.append(tz)
    if ctx.get('lang'):
        lines.append(f'- 語言：LANG={ctx["lang"]}')

    describe_cwd(ctx, lines)


def describe_cwd(ctx, lines):
    cwd = win_path(ctx.get('cwd')) if os.name == 'nt' else ctx.get('cwd')
    if cwd and os.path.isdir(cwd):
        lines.append(f'- 當前目錄：{cwd}')
        try:
            entries = sorted(os.listdir(cwd))
        except OSError:
            entries = []
        kinds = sorted({v for k, v in PROJECT_MARKERS.items() if k in entries})
        if kinds:
            lines.append('- 當前目錄專案型別：' + ', '.join(kinds))
        branch = git_branch(cwd)
        if branch:
            lines.append(f'- git 倉庫，當前分支：{branch}')
        shown = [e + ('/' if os.path.isdir(os.path.join(cwd, e)) else '') for e in entries[:40]]
        if shown:
            lines.append('- 當前目錄內容（前 40 項）：' + '  '.join(shown) + (' …' if len(entries) > 40 else ''))
    elif cwd:
        lines.append(f'- 當前目錄：{cwd}')


def describe_remote(ctx, lines):
    ssh = ctx.get('ssh') or {}
    if ssh:
        lines.append(f'- 位置：透過 WezTerm SSH Domain 連線的遠端伺服器（{ctx.get("domain")}，登入使用者 {ssh.get("user", "?")}）')
    else:
        lines.append('- 位置：遠端 Linux/Unix 伺服器（從本機終端 ssh 連線）')
    env_var = (ctx.get('user_vars') or {}).get('WEZ_ENV')
    if env_var:
        kv = dict(item.split('=', 1) for item in env_var.split(';') if '=' in item)
        names = {'os': '系統', 'arch': '架構', 'user': '當前使用者', 'shell': 'shell', 'pkg': '包管理器',
                 'init': '服務管理', 'tools': '已安裝的工具', 'host': '主機名', 'lang': '語言（LANG）',
                 'tz': 'shell 時區（TZ）', 'systz': '系統時區（cron、systemd、日誌按它記錄）'}
        for k, label in names.items():
            if kv.get(k):
                lines.append(f'- {label}：{kv[k]}')
        if kv.get('uid') == '0':
            lines.append('- 當前是 root，命令不要加 sudo')
    else:
        lines.append('- 伺服器未上報系統資訊，請根據螢幕輸出（提示符、登入資訊）推斷系統與使用者；推斷不出時按 Debian 13 處理')
    if ctx.get('cwd'):
        lines.append(f'- 當前目錄：{ctx["cwd"]}')


def build_env_text(ctx, screen_lines=40):
    lines = []
    if ctx.get('env') == 'linux':
        describe_remote(ctx, lines)
    else:
        describe_local(ctx, lines)
    if ctx.get('title'):
        lines.append(f'- 窗格標題：{IPV4_RE.sub("<IP>", ctx["title"])}')

    screen = redact(ctx.get('screen') or '')[-screen_lines:]
    if screen:
        lines += ['', '【螢幕最近輸出（已脫敏，最後一行通常是當前提示符）】'] + screen

    snippets = ctx.get('snippets') or []
    if snippets:
        lines += ['', '【使用者收藏的命令（分組 | 名稱 | 命令）】']
        lines += [f'{s.get("group")} | {s.get("name")} | {s.get("cmd")}' for s in snippets[:80]]
    return '\n'.join(lines)


QUOTE_BAD = 'pwsh 的 -Command 用了雙引號'


def check_commands(ctx, raw):
    """核對 AI 給的命令。本機 bash 可以實地核對命令是否存在；遠端和 PowerShell 無法核對，原樣返回。
    在 TUI 裡：只核對會在本機 Git Bash 執行的 ! 命令；斜槓命令、# 快捷鍵說明、提示詞都不核對。
    返回 (能用的命令, {剔除的命令: [問題]})。"""
    tui_id = (ctx.get('tui') or {}).get('id')
    verify = ctx.get('env') == 'gitbash'

    def to_check(cmd):
        if not tui_id or tui_id in ('other', 'tmux'):
            return cmd
        if tui_id in TUI_BASH_PREFIX and cmd.startswith('!'):
            return cmd[1:].strip()
        return None

    good, bad = [], {}
    for c in raw or []:
        if not isinstance(c, dict):
            continue
        cmd = str(c.get('cmd', '')).strip()
        if not cmd:
            continue
        check = to_check(cmd) if verify else None
        if check:
            fixed = fix_native_args(check)
            if fixed != check:   # 能確定怎麼改的直接改好（保留 TUI 的 ! 字首）
                cmd = cmd[:len(cmd) - len(check)] + fixed
                check = fixed
        problems = missing_commands(check) if check else []
        if check and pwsh_quote_problem(check):
            problems.append(QUOTE_BAD)
        if problems:
            bad[cmd] = problems
        else:
            good.append({'cmd': cmd, 'desc': str(c.get('desc', '')).strip(), 'danger': bool(c.get('danger'))})
    return good, bad


def retry_note(bad):
    """把剔除的原因寫成給 AI 的提醒，讓它重答一次。"""
    problems = {p for ps in bad.values() for p in ps}
    notes = []
    names = sorted(problems - {QUOTE_BAD})
    if names:
        notes.append(f'你用了本機不存在的命令 {", ".join(names)}，已實測不可用，'
                     '請只用環境資訊裡確認存在的命令或 Windows 自帶命令')
    if QUOTE_BAD in problems:
        notes.append("pwsh 的 -Command 引數放在了雙引號裡，裡面的 $ 會先被 bash 展開、結尾的 \\\" 會把引號轉義掉，"
                     "外層必須改成單引號 pwsh -NoProfile -Command '...'，PowerShell 裡面的字串用雙引號；"
                     "能用 bash 或 Windows 自帶命令做到的，就不要用 pwsh")
    return '（注意：上一輪的候選不能用：' + '；'.join(notes) + '。請重新回答。）'


def lang_hint_for(query, field):
    """回答語言跟隨提問（只寫在 system 裡時模型常忽略，所以在使用者訊息末尾再明確一次）：
    全是 ASCII 的當英文；有漢字、沒有假名的是中文；別的（日文、韓文、俄文……）照提問的語言。
    <佔位> 也跟著：系統提示是中文的，不說的話英文提問也會給出 <容器名>。"""
    if query.isascii():
        return f'\n\n(Write {field} and every <placeholder> in English.)'
    if re.search(r'[㐀-鿿]', query) and not re.search(r'[぀-ヿ]', query):
        return f'\n\n（{field} 請跟隨提問語言，繁體提問用繁體中文、簡體提問用簡體中文。）'
    return f'\n\n(Write {field} and every <placeholder> in the language of the question.)'


def cmd_ask(args):
    cfg = load_config()
    ctx = {'env': args.env, 'cwd': args.cwd}
    if args.ctx:
        try:
            with open(args.ctx, encoding='utf-8') as f:
                ctx.update(json.load(f))
        finally:
            try:
                os.remove(args.ctx)
            except OSError:
                pass
    env_text = build_env_text(ctx)
    if args.debug:
        print(env_text, file=sys.stderr)
    system = ASK_SYSTEM.format(env=env_text, tz=local_time_text())
    tui_text = describe_tui(ctx)
    if tui_text:
        system += '\n' + tui_text
        if args.debug:
            print(tui_text, file=sys.stderr)
    lang_hint = lang_hint_for(args.query, 'desc')

    def ask_once(query):
        result = chat(cfg, cfg['model'], system, query + lang_hint, max_tokens=1500, effort='low', timeout=40)
        return check_commands(ctx, result.get('commands', []))

    commands, bad = ask_once(args.query)
    if bad and len(commands) < 2:
        # 候選被剔除太多：把實測結果反饋給 AI 重答一次
        feedback = f'{args.query}\n\n' + retry_note(bad)
        retry, bad2 = ask_once(feedback)
        commands += [c for c in retry if c['cmd'] not in {x['cmd'] for x in commands}]
        bad.update(bad2)
    if args.debug and bad:
        print('剔除：' + json.dumps(bad, ensure_ascii=False), file=sys.stderr)
    return {'ok': True, 'commands': commands, 'dropped': len(bad)}


# ---------------------------------------------------------------- chat（側邊欄 AI 檢視，261202）

CHAT_SYSTEM = """你是 WezTerm 終端右側側邊欄裡的 AI 助手，和使用者多輪對話，幫使用者在左邊的終端裡把事情做完。
你給的命令會顯示成卡片，使用者點“執行”後直接在左邊終端執行（自動回車），跑完後側邊欄會自動把螢幕輸出發回給你，你接著判斷下一步。
帶 <尖括號> 佔位的命令不會直接執行，只填進輸入行讓使用者改；danger 為 true 的命令要使用者再點一次才執行。所以能確定的引數直接寫進命令，別用佔位。
【環境資訊】和【螢幕最近輸出】是使用者這次發訊息時，從左邊終端當前窗格實時採集的：
- 使用者可能已經執行了你上一輪給的命令。先看【螢幕最近輸出】裡的結果，判斷成功還是失敗：失敗就說明原因並給出修正命令；成功就接著給下一步；事情已經做完就直接說，不要硬湊命令。
- 系統/發行版決定包管理器和服務管理方式（apt/dnf/pkg/nix…、systemd 與否）。
- Windows 本機預設是 Git Bash：給 bash 寫法，優先用 bash 和 GNU 工具，按【環境資訊】裡“本機 bash 的寫法”選擇；只有窗格本身是 PowerShell 時才給 PowerShell 語法。
- macOS 本機：給 zsh/bash 寫法，用 macOS 自帶的 BSD 命令和 Homebrew，按【環境資訊】裡的 macOS 寫法選擇。
- 當前使用者是 root 時不要加 sudo；非 root 需要提權時加 sudo。
- 優先使用環境裡已安裝的工具；需要的工具沒裝時，先給使用已有工具的替代寫法，再給安裝命令。
- 【使用者收藏的命令】裡有合適的，優先採用使用者的寫法。
- 使用者本機時區 {tz}：“今天”“最近一小時”等時間按這個時區理解。

【環境資訊】
{env}

回答要求：
- reply：直接回答，純文字，可以分幾行；不用 Markdown 標記（不要 **、#、```、表格）。一般不超過 150 字，解釋報錯時把原因說清楚。語言跟隨使用者提問（英文用英文、繁體中文用繁體中文、簡體中文用簡體中文）。
- commands：0~3 條，按執行順序排；只是解釋、閒聊或者事情已經做完時給空陣列。cmd 是單行命令（多步用 && 連線），需要使用者填寫的部分用 <尖括號> 佔位；desc 一句話說明，中文不超過 30 字；danger：刪除資料、覆蓋檔案、停服務、重啟、改許可權等不可逆操作時為 true。
- 只輸出 JSON：{{"reply":"...","commands":[{{"cmd":"...","desc":"...","danger":false}}]}}"""

CHAT_HISTORY = 16   # 最多帶上之前的幾條訊息


def chat_history(messages):
    """WezTerm 記的對話 → API 的 messages。AI 的回答原樣還原成它當時輸出的 JSON，讓它保持同樣的格式。"""
    out = []
    for m in (messages or [])[-CHAT_HISTORY:]:
        if m.get('role') == 'user':
            out.append({'role': 'user', 'content': str(m.get('content', ''))})
        elif m.get('role') == 'assistant':
            out.append({'role': 'assistant', 'content': json.dumps(
                {'reply': m.get('reply', ''), 'commands': m.get('commands', [])}, ensure_ascii=False)})
    # 兩條 user 不能挨著（上一次出錯沒有回答時會這樣）：合併
    merged = []
    for m in out:
        if merged and merged[-1]['role'] == m['role']:
            merged[-1]['content'] += '\n' + m['content']
        else:
            merged.append(m)
    if merged and merged[0]['role'] != 'user':
        merged.pop(0)
    return merged


def cmd_chat(args):
    with open(args.req, encoding='utf-8') as f:
        req = json.load(f)
    try:
        os.remove(args.req)
    except OSError:
        pass
    global LANG
    LANG = req.get('lang') or LANG
    cfg = load_config()
    ctx = req.get('ctx') or {}
    ctx.setdefault('env', 'macos' if IS_MAC else 'gitbash')
    query = str(req.get('query', '')).strip()
    if not query:
        raise RuntimeError(T('The question is empty', '問題是空的', '问题是空的'))
    env_text = build_env_text(ctx, screen_lines=80)
    system = CHAT_SYSTEM.format(env=env_text, tz=local_time_text())
    tui_text = describe_tui(ctx)
    if tui_text:
        # ASK_TUI_RULES 說的是 cmd 欄位，chat 的命令也在 commands[].cmd 裡，規則照樣適用
        system += '\n' + tui_text
    if args.debug:
        print(system, file=sys.stderr)
    user = query
    filled = [str(c) for c in (req.get('filled') or []) if str(c).strip()]
    if filled:
        user += '\n\n（上一輪我把這些命令填進了終端：' + '；'.join(filled[-5:]) + '。執行結果看【螢幕最近輸出】。）'
    ran = [str(c) for c in (req.get('ran') or []) if str(c).strip()]
    if ran:
        user += '\n\n（剛才在終端執行了：' + '；'.join(ran[-5:]) + '。執行結果看【螢幕最近輸出】。）'
    user += lang_hint_for(query, '"reply", "desc"')
    history = chat_history(req.get('messages'))

    def chat_once(text):
        result = chat(cfg, cfg['model'], system, text, max_tokens=2000, effort='low', timeout=60, history=history)
        if not isinstance(result, dict):
            raise RuntimeError(T('The AI returned JSON that is not an object', 'AI 返回的 JSON 不是物件', 'AI 返回的 JSON 不是对象'))
        commands, bad = check_commands(ctx, result.get('commands'))
        return str(result.get('reply', '')).strip(), commands, bad

    reply, commands, bad = chat_once(user)
    if bad and not commands:
        reply2, commands2, bad2 = chat_once(user + '\n\n' + retry_note(bad))
        if commands2 or not commands:
            reply, commands = reply2 or reply, commands2
        bad.update(bad2)
    if args.debug and bad:
        print('剔除：' + json.dumps(bad, ensure_ascii=False), file=sys.stderr)
    if not reply and not commands:
        raise RuntimeError(T('The AI gave no answer', 'AI 沒有給出回答', 'AI 没有给出回答'))
    return {'ok': True, 'reply': reply, 'commands': commands[:5], 'dropped': len(bad)}


# ---------------------------------------------------------------- analyze

def read_history():
    """本機 ~/.bash_history（261103 解除安裝 zsh 後只有這一份；# 開頭的是 HISTTIMEFORMAT 的時間戳行）。"""
    lines = []
    bash = os.path.join(HOME, '.bash_history')
    if os.path.exists(bash):
        with open(bash, encoding='utf-8', errors='replace') as f:
            lines += [l for l in f.read().splitlines() if not l.startswith('#')]
    # zsh（macOS 預設）：擴充套件格式的行是 “: 時間:0;命令”
    zsh = os.path.join(HOME, '.zsh_history')
    if os.path.exists(zsh):
        with open(zsh, encoding='utf-8', errors='replace') as f:
            lines += [re.sub(r'^: \d+:\d+;', '', l) for l in f.read().splitlines()]
    return lines


def read_usage():
    items = []
    if os.path.exists(USAGE_FILE):
        with open(USAGE_FILE, encoding='utf-8') as f:
            for line in f:
                try:
                    items.append(json.loads(line))
                except ValueError:
                    pass
    return items


def sanitize(cmd):
    cmd = cmd.strip()
    if not cmd or len(cmd) > 400 or NOISE_RE.search(cmd) or SECRET_RE.search(cmd):
        return None
    return IPV4_RE.sub('<IP>', cmd)


ANALYZE_SYSTEM = """你幫使用者整理終端常用命令，生成命令面板的分組。
{who}
輸入是使用者的命令歷史（已脫敏，IP 替換為 <IP>）及出現次數，以及在命令面板裡選用過的命令。

要求：
- 找出真正常用、值得收藏的命令，按用途分 3~8 組，每組 3~15 條；忽略 cd/ls/clear/exit 這類過於簡單的命令和明顯的打錯。
- 相似命令合併成通用寫法，變化部分用 <尖括號> 佔位（如 docker logs -f <容器名>）。
- 使用者已有的手寫命令（下面列出）不要重複收錄。
- group：分組名，用{lang}，以「AI·」開頭；env：適用環境陣列，取值 linux / gitbash / pwsh / macos，通用指令可省略。
- name：簡短名稱，用{lang}（中文 ≤12 字，英文 ≤5 個詞）；run：唯讀且無需填引數的指令為 true，其餘為 false。
- 只輸出 JSON：{"groups":[{"group":"AI·...","env":["linux"],"items":[{"name":"...","cmd":"...","run":false}]}],
  "summary":"用{lang}寫 2~4 句，總結使用者的指令使用習慣與建議"}"""


def lua_str(s):
    s = s.replace('\\', '\\\\').replace('"', '\\"').replace('\r', '\\r').replace('\n', '\\n')
    return '"' + s + '"'


def write_ai_snippets(groups, summary):
    out = [
        '-- Written by snip_ai.py analyze, and again the next time: do not edit',
        f'-- {time.strftime("%Y-%m-%d %H:%M:%S")}',
    ]
    for line in (summary or '').splitlines():
        out.append('-- ' + line)
    out.append('return {')
    for g in groups:
        env = [e for e in g.get('env') or [] if e in VALID_ENVS]
        env_part = (', env = { ' + ', '.join(lua_str(e) for e in env) + ' }') if env else ''
        out.append(f'  {{ group = {lua_str(str(g.get("group", "AI")))}{env_part}, items = {{')
        for it in g.get('items', []):
            cmd = str(it.get('cmd', '')).strip()
            if not cmd:
                continue
            run = ', run = true' if it.get('run') else ''
            out.append(f'    {{ name = {lua_str(str(it.get("name", cmd))[:30])}, cmd = {lua_str(cmd)}{run} }},')
        out.append('  } },')
    out.append('}')
    tmp = AI_SNIPPETS_FILE + '.tmp'
    with open(tmp, 'w', encoding='utf-8', newline='\n') as f:
        f.write('\n'.join(out) + '\n')
    os.replace(tmp, AI_SNIPPETS_FILE)


def cmd_analyze(args):
    cfg = load_config()
    print(T('Reading the history of commands…', '讀取命令歷史…', '读取命令历史…'))
    raw = read_history()
    counter = collections.Counter()
    dropped = 0
    for line in raw:
        s = sanitize(line)
        if s is None:
            dropped += line.strip() != ''
            continue
        counter[s] += 1

    usage = collections.Counter()
    for u in read_usage():
        s = sanitize(str(u.get('cmd', '')))
        if s:
            usage[(u.get('env') or '?', s)] += 1

    top = counter.most_common(400)
    print(T('History: {} lines, {} different commands, {} skipped as noise or possible secrets; used from the panel: {}',
            '歷史 {} 行，去重後 {} 條，跳過噪聲或可能含金鑰的 {} 行；面板使用記錄 {} 次',
            '历史 {} 行，去重后 {} 条，跳过噪声或可能含密钥的 {} 行；面板使用记录 {} 次')
          .format(len(raw), len(counter), dropped, sum(usage.values())))
    if not top and not usage:
        print(T('There are no commands to look at.', '沒有可分析的命令。', '没有可分析的命令。'))
        return {'ok': False, 'error': 'empty'}

    existing = ''
    if os.path.exists(USER_SNIPPETS_FILE):
        with open(USER_SNIPPETS_FILE, encoding='utf-8') as f:
            # cmd 可能寫成 '...'、"..." 或 [[...]]
            existing = '\n'.join(m.group(2) if m.group(1) else m.group(3) for m in
                                 re.finditer(r"cmd\s*=\s*(?:(['\"])(.*?)\1|\[\[(.*?)\]\])", f.read(), re.S))

    parts = ['## 本機命令歷史（次數\t命令）'] + [f'{n}\t{c}' for c, n in top]
    parts += ['', '## 命令面板使用記錄（次數\t環境\t命令）'] + [f'{n}\t{e}\t{c}' for (e, c), n in usage.most_common(200)]
    parts += ['', '## 使用者已有的手寫命令（不要重複）', existing]

    payload = '\n'.join(parts)
    with open(os.path.join(AI_DIR, 'last_payload.txt'), 'w', encoding='utf-8', newline='\n') as f:
        f.write(payload)
    print(T('{} commands of the history and {} of the panel will be sent to {} ({}). '
            'What is sent is in ~/.wezterm-ai/last_payload.txt, if you want to check it first',
            '將傳送 {} 條歷史命令 + {} 條面板記錄到 {}（{}）（內容已存 ~/.wezterm-ai/last_payload.txt，可先檢查）',
            '将发送 {} 条历史命令 + {} 条面板记录到 {}（{}）（内容已存 ~/.wezterm-ai/last_payload.txt，可先检查）')
          .format(len(top), len(usage), service_name(cfg), cfg['analyze_model']))
    if args.pause:
        try:
            input(T('Enter to go on, Ctrl+C to cancel… ', '按 Enter 繼續，Ctrl+C 取消… ', '按 Enter 继续，Ctrl+C 取消… '))
        except (KeyboardInterrupt, EOFError):
            print('\n' + T('Cancelled.', '已取消。', '已取消。'))
            return {'ok': False, 'error': 'cancelled'}

    print(T('{} is working on it, usually for 20 to 60 seconds…', '呼叫 {} 分析中（通常 20~60 秒）…', '正在用 {} 分析（通常 20~60 秒）…')
          .format(cfg['analyze_model']))
    t = time.time()
    who = ('使用者環境：macOS 本機（zsh）+ 可能經 SSH 連線的 Linux 伺服器。本機命令用 zsh/bash 寫法和 macOS 自帶的 BSD 工具。'
           if IS_MAC else
           '使用者環境：Windows 本機（預設 shell 是 Git Bash，MSYS2 執行時）+ 可能經 SSH 連線的 Linux 伺服器。\n'
           "本機命令一律用 bash 寫法；只有 Windows 專屬操作才用 pwsh -NoProfile -Command '...'（外層單引號）。")
    result = chat(cfg, cfg['analyze_model'], ANALYZE_SYSTEM.replace('{who}', who).replace('{lang}', T('英文', '繁體中文', '簡體中文')), payload,
                  max_tokens=16000, effort='high', timeout=300)
    groups = result.get('groups') or []
    write_ai_snippets(groups, result.get('summary', ''))
    print(T('Done in {:.0f} s: {} groups, {} commands → {}', '完成（{:.0f} 秒）：生成 {} 個分組，{} 條命令 → {}',
            '完成（{:.0f} 秒）：生成 {} 个分组，{} 条命令 → {}')
          .format(time.time() - t, len(groups), sum(len(g.get('items', [])) for g in groups), AI_SNIPPETS_FILE))
    if result.get('summary'):
        print('\n' + result['summary'])
    return {'ok': True}


# ---------------------------------------------------------------- settings
# 261115：標籤欄右上角齒輪 → AI 設定。WezTerm 呼叫這幾個子命令，stdout 輸出一行 JSON。
# 只改 .env 裡對應的那一行，其他行（註釋、金鑰）原樣保留；換 API Key 前先備份 .env。

def env_file_path():
    cfg = {}
    if os.path.exists(CONFIG_FILE):
        with open(CONFIG_FILE, encoding='utf-8') as f:
            cfg = json.load(f)
    return cfg.get('env_file') or DEFAULT_ENV_FILE


# 模型列表怎麼排（261215）：一家動輒幾十個模型，能對話的排前面，版本新的在上，同一版本里檔次高的在上；
# 語音、影象、嵌入這類不能對話的單獨放（others），設定頁不列出來，但使用者填了它也不算填錯
NOT_CHAT_WORDS = ('tts', 'whisper', 'transcri', 'embed', 'image', 'dall', 'sora', 'realtime', 'audio',
                  'moderation', 'live', 'translate', 'davinci', 'babbage', 'rerank', 'speech')
SPECIAL_WORDS = ('healthcare', 'codex', 'search', 'latest')      # 專門用途的，排在通用的後面
TIER_RANK = {'ultra': 0, 'max': 0, 'astra': 0, 'opus': 0, 'pro': 1, 'plus': 2, 'sol': 2, 'large': 2,
             'sonnet': 3, 'terra': 4, 'medium': 4, 'mini': 5, 'luna': 5, 'flash': 5, 'haiku': 5,
             'small': 5, 'air': 5, 'lite': 6, 'nano': 6, 'tiny': 6}
SNAPSHOT = re.compile(r'-(\d{4}-\d{2}-\d{2}|\d{4})$')             # gpt-5.5-2026-04-23、gpt-4-0613 這類定版


def model_rank(m):
    mid = m['id']
    base = SNAPSHOT.sub('', mid.rsplit('/', 1)[-1].lower())
    words = [w for w in re.split(r'[-_.:]+', base) if w]
    v = re.search(r'(\d+(?:\.\d+)*)', base) or re.search(r'(\d+(?:\.\d+)*)', str(m.get('name') or ''))
    # 補齊成三段再取負：6.3 → (-6, -3, 0) 排在 6 → (-6, 0, 0) 前面
    version = tuple(-int(x) for x in (v.group(1).split('.') + ['0', '0'])[:3]) if v else ()
    tier = next((TIER_RANK[w] for w in words if w in TIER_RANK), 3)
    special = any(w.startswith(SPECIAL_WORDS) for w in words)
    return (special, not version, version, tier, mid != SNAPSHOT.sub('', mid), -(m.get('created') or 0), mid)


def list_models_split(cfg):
    """返回 (能對話的模型，按新、強排好, 其他模型)。"""
    data = [m for m in api_request(cfg, '/models').get('data', []) if isinstance(m, dict) and m.get('id')]
    chat, others = [], []
    for m in data:
        words = re.split(r'[-_.:/]+', m['id'].lower())
        (others if any(w.startswith(NOT_CHAT_WORDS) for w in words) else chat).append(m)
    return [m['id'] for m in sorted(chat, key=model_rank)], sorted(m['id'] for m in others)


def list_models(cfg):
    models, others = list_models_split(cfg)
    return models + others


def check_connection(cfg):
    """測試介面地址、key 和模型能不能用：先取模型列表；這家沒有 /models 的話，發一句很短的對話。"""
    start = time.time()
    try:
        models, others = list_models_split(cfg)
    except ApiError as e:
        if e.code not in (404, 405):
            raise
        models, others = None, []
    every = (models or []) + others
    if models is None:
        post_chat(cfg, {'model': cfg['model'], 'messages': [{'role': 'user', 'content': 'ping'}],
                        'max_tokens': 16}, 30)
        model_ok = True
    else:
        model_ok = cfg['model'] in every if every else True
    return {'ms': round((time.time() - start) * 1000), 'models': models or [], 'others': others,
            'model': cfg['model'], 'model_ok': model_ok, 'analyze_model': cfg['analyze_model'],
            'analyze_ok': (cfg['analyze_model'] in every) if every else True}


def key_tail(key):
    """只顯示開頭 3 個和最後 4 個字元，例如 sk-…a1b2；不帶括號，括號由顯示它的地方加。"""
    return key[:3] + '…' + key[-4:] if len(key) > 12 else T('too short, is it right?', '太短，可能填錯了', '太短，可能填错了')


def set_env_values(path, updates):
    """把 .env 裡 NAME=... 這幾行換成新值（值是 None 就刪掉這一行），沒有的追加在末尾；原來的換行符和其他行不變。
    先寫臨時檔案再替換，寫到一半出錯也不會把唯一一份 .env 弄壞。"""
    with open(path, encoding='utf-8', newline='') as f:
        lines = f.readlines()
    eol = '\r\n' if lines and lines[0].endswith('\r\n') else '\n'
    todo = dict(updates)
    out = []
    for line in lines:
        m = re.match(r'\s*([A-Za-z_][A-Za-z0-9_]*)\s*=', line)
        if m and m.group(1) in updates:
            name = m.group(1)
            value = updates[name]
            todo.pop(name, None)
            if value is None:
                continue
            ending = line[len(line.rstrip('\r\n')):] or eol
            out.append(f'{name}={value}{ending}')
        else:
            out.append(line)
    todo = {k: v for k, v in todo.items() if v is not None}
    if todo:
        if out and not out[-1].endswith(('\n', '\r')):
            out[-1] += eol
        out += [f'{k}={v}{eol}' for k, v in todo.items()]
    tmp = path + '.tmp'
    with open(tmp, 'w', encoding='utf-8', newline='') as f:
        f.writelines(out)
    keep_private(tmp, path)
    os.replace(tmp, path)


def keep_private(path, like):
    """新寫的檔案（臨時檔案、備份）許可權和原來的 .env 一樣，原來只有自己能讀的就還是隻有自己能讀。"""
    if os.name != 'nt':
        os.chmod(path, os.stat(like).st_mode & 0o777)


def settings_result(cfg):
    d = read_defaults()
    key = cfg.get('api_key') or ''
    return {'ok': True, 'base_url': cfg['base_url'], 'model': cfg['model'], 'analyze_model': cfg['analyze_model'],
            'has_key': bool(key), 'key': key_tail(key) if key else '', 'key_source': cfg['key_source'],
            'service': service_name(cfg) if cfg['base_url'] else '',
            'default_base_url': norm_url(d.get('base_url', '')), 'default_model': d.get('model', ''),
            'customized': bool(read_own_settings()), 'env_file': env_file_path()}


def cmd_settings(args):
    return settings_result(load_config(require_key=False))


def cmd_models(args):
    # 查模型列表只要地址和 key：還沒選模型時正要從列表裡挑
    cfg = load_config(require_key=False)
    if not cfg['base_url']:
        raise no_url()
    if not cfg['api_key']:
        raise no_key()
    models, others = list_models_split(cfg)
    return {'ok': True, 'models': models, 'others': others, 'model': cfg['model'],
            'analyze_model': cfg['analyze_model']}


def cmd_legacy(args):
    """以前存在 .env 裡的設定（含 API Key），設定頁第一次開啟時搬進 WezTerm 配置檔案。"""
    return dict(read_own_settings(), ok=True, env_file=env_file_path())


def cmd_test(args):
    cfg = load_config()
    return dict(check_connection(cfg), ok=True, key=key_tail(cfg['api_key']))


def cmd_set(args):
    """改設定。只要格式對就儲存，儲存後用新設定測一次連線，結果一起返回：
    換介面要改三項，一項一項儲存，中間那幾步本來就連不上，不能因為測不通就不讓存。"""
    path = env_file_path()
    updates = {}
    if args.reset:
        for names in ENV_KEYS.values():
            for name in names:
                updates[name] = None
    if args.base_url is not None:
        url = norm_url(args.base_url)
        if not re.fullmatch(r'https?://[^\s/]+(/\S*)?', url):
            raise RuntimeError(T(
                'The address must start with http:// or https://, such as https://api.openai.com/v1',
                '介面位址要以 http:// 或 https:// 開頭，例如 https://api.openai.com/v1',
                '接口地址要以 http:// 或 https:// 开头，例如 https://api.openai.com/v1'))
        updates['AI_BASE_URL'] = url
    if args.model is not None:
        model = args.model.strip()
        if not re.fullmatch(r'\S+', model):
            raise RuntimeError(T('The name of a model has no spaces', '模型名不能有空格', '模型名不能有空格'))
        updates['AI_MODEL'] = model
    if args.analyze_model is not None:
        updates['AI_ANALYZE_MODEL'] = args.analyze_model.strip() or None
    if args.api_key_file:
        # 新 Key 由 WezTerm 寫在臨時檔案裡傳過來（不放命令列引數），讀完就刪
        with open(args.api_key_file, encoding='utf-8') as f:
            key = f.read().strip()
        os.remove(args.api_key_file)
        if not re.fullmatch(r'[\x21-\x7e]{3,}', key):
            raise RuntimeError(T(
                "This doesn't look like an API key: letters, digits and symbols without spaces",
                '這不像 API Key：應該是一串沒有空格的英文字母、數字和符號',
                '这不像 API Key：应该是一串没有空格的英文字母、数字和符号'))
        updates['AI_API_KEY'] = key
    if not updates:
        raise RuntimeError(T('Nothing to change', '沒有要改的設定', '没有要改的设置'))
    if os.path.exists(path):
        if args.api_key_file or args.reset:
            backup = path + '.bak-' + time.strftime('%Y-%m-%d-%H%M')
            with open(path, 'rb') as src, open(backup, 'wb') as dst:
                dst.write(src.read())
            keep_private(backup, path)
    elif not args.reset:
        # 第一次改：建 .env，只有自己能讀
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, 'w', encoding='utf-8', newline='\n') as f:
            f.write('# The AI of WezTerm (OpenAI-compatible), written by its settings; what is not here has the default\n')
        if os.name != 'nt':
            os.chmod(path, 0o600)
    if os.path.exists(path):
        set_env_values(path, updates)
    cfg = load_config(require_key=False)
    result = settings_result(cfg)
    try:
        load_config()   # 缺地址、key 或模型時，報的就是缺哪一項
        result['test'] = check_connection(cfg)
    except Exception as e:
        result['test_error'] = str(e)
    return result


def main():
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding='utf-8')
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest='mode', required=True)
    a = sub.add_parser('ask')
    a.add_argument('--env', default='gitbash')
    a.add_argument('--cwd', default='')
    a.add_argument('--ctx', help='WezTerm 寫入的環境 JSON 檔案（讀後刪除）')
    a.add_argument('--debug', action='store_true', help='把發給 AI 的環境資訊列印到 stderr')
    a.add_argument('query')
    c = sub.add_parser('chat', help='側邊欄 AI 檢視的多輪對話（261202）')
    c.add_argument('--req', required=True, help='WezTerm 寫入的請求 JSON 檔案（讀後刪除）')
    c.add_argument('--debug', action='store_true', help='把 system 提示列印到 stderr')
    an = sub.add_parser('analyze')
    an.add_argument('--pause', action='store_true', help='傳送前確認、結束後等待按鍵（在 WezTerm 新標籤頁裡執行時用）')
    # AI 設定（261115，標籤欄齒輪按鈕用）
    sub.add_parser('legacy', help='以前存在 .env 裡的設定，搬進 WezTerm 配置檔案用')
    sub.add_parser('settings', help='當前設定：介面地址、模型、API Key 末 4 位、是不是預設的')
    sub.add_parser('models', help='介面現在能用的模型')
    sub.add_parser('test', help='測試連線：取一次模型列表；介面沒有 /models 就發一句很短的對話')
    st = sub.add_parser('set', help='改 .env 裡的介面地址、模型或 API Key，改完測一次連線')
    st.add_argument('--base-url')
    st.add_argument('--model')
    st.add_argument('--analyze-model', help='空字串表示跟問答模型一樣')
    st.add_argument('--api-key-file', help='新 API Key 所在的臨時檔案（讀後刪除）')
    st.add_argument('--reset', action='store_true', help='刪掉自己設的項，回到程式自帶的預設介面')
    args = p.parse_args()

    json_modes = {'ask': cmd_ask, 'chat': cmd_chat, 'settings': cmd_settings, 'models': cmd_models,
                  'test': cmd_test, 'set': cmd_set, 'legacy': cmd_legacy}
    if args.mode in json_modes:
        try:
            print(json.dumps(json_modes[args.mode](args), ensure_ascii=False))
        except Exception as e:  # 給 Lua 端統一的錯誤格式
            code = {'code': 'setup'} if isinstance(e, SetupError) else {}
            print(json.dumps({'ok': False, 'error': str(e), **code}, ensure_ascii=False))
    else:
        code = 0
        try:
            cmd_analyze(args)
        except Exception as e:
            print(T('It failed: ', '分析失敗：', '分析失败：') + str(e))
            code = 1
        if args.pause:
            try:
                input('\n' + T('Enter to close… ', '按 Enter 關閉… ', '按 Enter 关闭… '))
            except (KeyboardInterrupt, EOFError):
                pass
        sys.exit(code)


if __name__ == '__main__':
    main()
