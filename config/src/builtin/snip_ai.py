"""WezTerm 命令面板和侧边栏的 AI 后端（任意 OpenAI 兼容接口，默认 DeepSeek）。

用法：
  python snip_ai.py ask --env linux|gitbash|pwsh [--cwd PATH] QUERY
      自然语言 → 候选命令，stdout 输出 JSON：{"ok": true, "commands": [{"cmd", "desc", "danger"}]}
  python snip_ai.py analyze
      分析本机 bash 历史 + 面板使用记录，生成 ~/.wezterm-ai/snippets_ai.lua（AI 分组）
  python snip_ai.py chat --req FILE
      侧边栏 AI 视图的多轮对话（261202）：FILE 是 WezTerm 写的 JSON（问题、之前的对话、当前窗格环境），读后删除；
      stdout 输出 JSON：{"ok": true, "reply": "...", "commands": [{"cmd", "desc", "danger"}]}
  python snip_ai.py settings | models | test
  python snip_ai.py set [--base-url URL] [--model M] [--analyze-model M] [--api-key-file F] [--reset]
      设置页用：看当前设置、列出模型、测试连接、改接口地址/模型/API Key、恢复默认

接口：OpenAI 格式（POST {base_url}/chat/completions，GET {base_url}/models），DeepSeek、OpenAI、
通义千问、Kimi、OpenRouter、本机的 Ollama 等都能用；base_url 填到 /v1 这一级（各家文档里的 base_url）。
配置：用户自己的设置在 ~/.wezterm-ai/.env（AI_BASE_URL / AI_MODEL / AI_API_KEY / AI_ANALYZE_MODEL；
旧的 DEEPSEEK_* 也认）；~/.wezterm-ai/config.json 里写了 env_file 的，用那个 .env。
没设的项用同目录 ai_defaults.json 里程序自带的默认值；默认的 API Key 只发给默认的接口地址。
只依赖 Python 标准库（3.8 起）。

这是随 WezTerm 程序一起发的版本（261204）：程序第一次用到时写到数据目录的 builtin/ 下，
~/.wezterm-ai/snip_ai.py 存在时侧边栏优先用那一份。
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

# 发送给 AI 前必须删除的行：可能含密钥、令牌、密码
SECRET_RE = re.compile(
    r'(?i)(api[_-]?key|token|secret|passw|passwd|bearer|authorization|cookie|private[_-]?key'
    r'|sk-[a-z0-9]{16,}|ghp_[a-z0-9]{20,}|github_pat_|xox[bp]-|AKIA[0-9A-Z]{12,}'
    r'|^\s*export\s+\w+=|--password|\b(mysql|mysqldump|sshpass|psql)\b.*\s-p)'
)
IPV4_RE = re.compile(r'\b(?:\d{1,3}\.){3}\d{1,3}\b')
# 不是用户手敲的噪声：工具恢复 shell 选项留下的 set +o/shopt、微信输入法残留的 "Function Key N"
NOISE_RE = re.compile(r'^(set [+-]o \S+|shopt -[su] \S+|history( -[acrw])*)$|Function Key \d')


# 用户自己的设置默认放 ~/.wezterm-ai/.env；想放别处（比如跟着项目走）就在 config.json 里写 env_file
DEFAULT_ENV_FILE = os.path.join(AI_DIR, '.env')
# 程序自带的默认接口（随 WezTerm 一起写到这个脚本旁边）；用户没填的项用它
DEFAULTS_FILE = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'ai_defaults.json')
# “还没有……API Key”这几个字 WezTerm 用来认出“没设 key”，改的时候保留
NO_KEY_MESSAGE = ('还没有设置 AI 的 API Key。打开设置（侧边栏竖条最下面的齿轮），在“AI”一栏填接口地址、模型和 API Key，'
                  '每一项按 Enter 保存。')
NO_MODEL_MESSAGE = '还没有填 AI 的模型名。打开设置，在“AI”一栏的“模型”里填上，按 Enter 保存。'
# 设置项 → .env 里的名字：先认新的 AI_*，再认以前的 DEEPSEEK_*；写的时候只写 AI_*
ENV_KEYS = {'api_key': ('AI_API_KEY', 'DEEPSEEK_API_KEY'), 'base_url': ('AI_BASE_URL', 'DEEPSEEK_BASE_URL'),
            'model': ('AI_MODEL', 'DEEPSEEK_MODEL'), 'analyze_model': ('AI_ANALYZE_MODEL', 'DEEPSEEK_ANALYZE_MODEL')}


class ApiError(RuntimeError):
    """接口返回了 HTTP 错误：code 是状态码，body 是返回的正文（判断要不要换个参数重试用）。"""

    def __init__(self, code, body):
        hint = {401: '（API Key 不对或已失效）', 403: '（这个 key 没有权限）', 404: '（接口地址或模型名不对）',
                429: '（太频繁或额度用完了）'}.get(code, '')
        super().__init__(f'HTTP {code}{hint}: {error_text(body)}')
        self.code = code
        self.body = body


def error_text(body):
    """接口报错的正文缩成一行给人看：OpenAI 格式的 {"error": {"message": ...}} 只取那句话，别的压掉换行、截短。"""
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
    """读 KEY=VALUE 格式的 .env：忽略空行和 # 注释，值两边的引号去掉。"""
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
    """去掉两边空白和结尾的 /；把整段 .../chat/completions 粘进来的也截到 base_url。"""
    url = url.strip().rstrip('/')
    for tail in ('/chat/completions', '/completions'):
        if url.endswith(tail):
            url = url[:-len(tail)].rstrip('/')
    return url


def read_own_settings():
    """用户自己设的项（.env 和 config.json 里的），没设的不在里面。"""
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


def load_config(require_key=True):
    """要用的设置：用户自己设的项优先，没设的用 ai_defaults.json。
    默认的 API Key 只配默认的接口地址：用户换了地址又没填 key，就当没有 key，不把默认 key 发到别家。"""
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
            raise RuntimeError('还没有填 AI 的接口地址。打开设置，在“AI”一栏的“接口地址”里填上，按 Enter 保存。')
        if not cfg['api_key']:
            raise RuntimeError(NO_KEY_MESSAGE)
        if not cfg['model']:
            raise RuntimeError(NO_MODEL_MESSAGE)
    return cfg


def service_name(cfg):
    """给人看的接口名，例如 api.deepseek.com。"""
    return urllib.parse.urlparse(cfg['base_url']).netloc or cfg['base_url']


def local_time_text():
    """本机时区和现在的时间，给 AI 理解“今天”“最近一小时”。"""
    t = time.localtime()
    off = -(time.altzone if t.tm_isdst > 0 and time.daylight else time.timezone)
    sign = '+' if off >= 0 else '-'
    off = abs(off)
    name = time.tzname[1 if t.tm_isdst > 0 else 0]
    return f'UTC{sign}{off // 3600:02d}:{off % 3600 // 60:02d}（{name}），现在是 {time.strftime("%Y-%m-%d %H:%M", t)}'


def api_request(cfg, path, body=None, timeout=15):
    """GET（body 为 None）或 POST JSON 到 base_url + path，返回解析好的 JSON。"""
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
        raise RuntimeError(f'网络错误：{e.reason}（接口地址 {cfg["base_url"]}）') from None
    except ValueError:
        raise RuntimeError(f'{cfg["base_url"]}{path} 返回的不是 JSON，接口地址可能填错了（要填到 /v1 这一级）') from None


def post_chat(cfg, body, timeout):
    """POST /chat/completions。各家对可选参数的支持不一样：被以 400 拒绝时，按报错去掉或换掉那个参数再试。"""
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
                body.pop('response_format')                              # 不支持 JSON 模式，靠提示词
            else:
                raise
    raise RuntimeError('接口一直拒绝这次请求的参数')


def parse_reply(content):
    """模型回的 JSON：有的模型会包一层 ```json 代码块，或者前后带几句话，取出中间那个对象。"""
    try:
        return json.loads(content)
    except ValueError:
        pass
    m = re.search(r'\{.*\}', content, re.S)
    if m:
        return json.loads(m.group(0))
    raise ValueError('找不到 JSON 对象')


def chat(cfg, model, system, user, max_tokens, effort, timeout, history=()):
    """history：之前的对话（[{'role': 'user'|'assistant', 'content': ...}]），放在 system 和这次的 user 之间。"""
    body = {
        'model': model,
        'messages': [{'role': 'system', 'content': system}, *history, {'role': 'user', 'content': user}],
        'response_format': {'type': 'json_object'},
        'max_tokens': max_tokens,
        'reasoning_effort': effort,
    }
    # 模型偶尔返回空内容或坏掉的 JSON（261106 实测“查看内存占用最高的 5 个进程”约 1/4 的概率），自动重试一次
    for attempt in (1, 2):
        data = post_chat(cfg, body, timeout)
        try:
            choice = data['choices'][0]
            content = choice['message'].get('content') or ''
        except (KeyError, IndexError, TypeError):
            raise RuntimeError(f'接口返回的格式不对（不是 OpenAI 格式？）：{json.dumps(data, ensure_ascii=False)[:200]}') from None
        try:
            return parse_reply(content)
        except ValueError as e:
            err = f'AI 返回的不是有效 JSON（finish_reason={choice.get("finish_reason")}，{len(content)} 字）：{e}'
            print(f'第 {attempt} 次：{err}', file=sys.stderr)
    raise RuntimeError(err)


# ---------------------------------------------------------------- ask

ASK_SYSTEM = """你是终端命令助手。用户用自然语言描述想做的事，你给出可以直接粘贴到当前终端执行的命令。
下面的【环境信息】是从用户当前终端窗格实时采集的，务必据此选择命令：
- 系统/发行版决定包管理器和服务管理方式（apt/dnf/pkg/nix…、systemd 与否）。
- Windows 本机默认是 Git Bash：给 bash 写法，优先用 bash 和 GNU 工具，按【环境信息】里“本机 bash 的写法”选择；只有窗格本身是 PowerShell 时才给 PowerShell 语法。
- macOS 本机：给 zsh/bash 写法，用 macOS 自带的 BSD 命令和 Homebrew，按【环境信息】里的 macOS 写法选择。
- 当前用户是 root 时不要加 sudo；非 root 需要提权时加 sudo。
- 优先使用环境里已安装的工具；需要的工具没装时，先给使用已有工具的替代写法，再给安装命令。
- 【屏幕最近输出】能看出用户刚才在做什么、遇到什么报错；问题和它相关时，结合报错给出解决命令。
- 【用户收藏的命令】里有合适的，优先采用用户的写法。
- 用户本机时区 {tz}：“今天”“最近一小时”等时间按这个时区理解；改时区、写定时任务、查日志时间时注意【环境信息】里的时区说明。

【环境信息】
{env}

要求：
- 给 2~5 个候选，最常用、最稳妥的放第一个。宁缺毋滥：和问题不直接相关的命令不要拿来凑数。
- cmd 是单行命令（多步用 && 连接）；需要用户填写的部分用 <尖括号> 占位，如 <容器名>。
- desc 的语言跟随用户提问：用英文提问就用英文；其他情况用标准简体中文（中国大陆/新加坡规范用词，不用台湾用语）。一句话说明作用和关键参数，中文不超过 40 字。
- danger：会删除数据、覆盖文件、停服务、重启、改权限、清理镜像等不可逆操作时为 true。
- 只输出 JSON：{{"commands":[{{"cmd":"...","desc":"...","danger":false}}]}}"""

# 前台是 TUI 程序时追加的规则：答案要能直接输入到这个程序里
ASK_TUI_RULES = """
【当前在 TUI 程序里提问】用户按快捷键时，窗格前台运行的是 {label}，不是 shell 提示符。你给的 cmd 会被填进这个程序的输入框（不会自动回车），所以：
- 先判断用户要的是“这个程序自己的操作”（切模型、压缩上下文、恢复会话、权限、设置、退出等），还是“在这个程序里跑一条 shell 命令”（查文件、git、端口、进程等）。
- 程序自己的操作：给它的斜杠命令或输入写法，例如 /model。
- shell 命令：{shell_rule}
- 只能靠快捷键完成的操作（如 Shift+Tab、Esc、Ctrl+O）：cmd 写成以 # 开头的说明，例如 "# 快捷键：Shift+Tab 切换权限模式"；这类条目不会被发送，只提示用户。
- 不确定程序是否支持某条斜杠命令时，参考【屏幕最近输出】里的提示（很多程序会显示 "/ commands"、"! bash" 之类），宁可给 /help 也不要编造。
{guide}"""

TUI_GUIDE = {
    'claude': """Claude Code（Anthropic 的命令行编程助手）：
- 常用斜杠命令：/help /clear /compact [保留重点] /model /config /resume /context /cost /usage /status /init /memory /mcp /agents /hooks /permissions /add-dir /review /export /rewind /doctor /login /logout /exit；以输入 / 后弹出的列表为准。
- 以 ! 开头直接运行 shell 命令（本机是 Git Bash，规则同上面的本机 bash 环境）；@文件路径 引用文件。
- 快捷键：Shift+Tab 切换权限模式（默认/自动接受/计划…），Esc 中断，连按两次 Esc 回退到之前的消息，Ctrl+O 查看详细记录，Ctrl+C 两次退出。
- 用户也可以直接用自然语言让 Claude 做事；适合时可以给一条写好的提示词作为 cmd（不以 / 或 ! 开头）。""",
    'codex': """OpenAI Codex CLI：
- 常用斜杠命令：/model /approvals /new /resume /init /compact /diff /mention /status /review /mcp /quit；以输入 / 后弹出的列表为准。
- 以 ! 开头运行本地 shell 命令（Windows 上由 Codex 选择的 shell 执行，优先给跨 shell 通用的命令，如 git、Windows 自带命令）。
- 也可以直接用自然语言下达任务，适合时给一条写好的提示词作为 cmd。""",
    'pi': """pi（pi-coding-agent 命令行编程助手）：
- 屏幕底部提示“/ commands · ! bash”：/ 开头是程序命令，! 开头运行 bash 命令（本机 Git Bash）。
- 常见命令如 /model /settings /resume /new /compact /export /hotkeys，以输入 / 后的列表为准；Esc 中断，Ctrl+C 清空、Ctrl+D 退出，Ctrl+O 显示完整帮助。
- 也可以直接用自然语言下达任务。""",
    'gemini': """Gemini CLI：/ 开头是程序命令（/help /chat /memory /tools /mcp /stats /quit 等），! 开头运行 shell 命令，@ 引用文件。""",
    'opencode': """opencode：/ 开头是程序命令（/help /models /sessions /new /compact /share 等），! 开头运行 shell 命令。""",
    'vim': """Vim/Neovim：cmd 写成在普通模式下要输入的内容，Ex 命令以 : 开头（如 :%s/旧/新/g、:w、:set number），搜索以 / 开头。
如果用户当前可能在插入模式，在 desc 里提醒先按 Esc。不要给 shell 命令；确实需要时用 :!命令 的写法。""",
    'python': """Python 交互式解释器（REPL）：cmd 写成 Python 代码（单行；多步用 ; 连接），不要给 shell 命令；确实需要时用 import subprocess 或 os.system。
用 subprocess 读 Windows 命令（ping、ipconfig、tasklist、wevtutil 等）的输出时写 encoding='gbk'，不要用 text=True：本机设了 PYTHONUTF8=1，text=True 会按 UTF-8 解码成乱码。""",
    'node': """Node.js REPL：cmd 写成 JavaScript 代码（单行），REPL 命令以 . 开头（.help .exit .load）。""",
    'sql': """数据库命令行客户端：根据进程名和屏幕判断是 MySQL/MariaDB、PostgreSQL（psql）、SQLite、DuckDB、Redis 还是 MongoDB，
给对应的 SQL 或客户端命令（psql 的 \\dt \\d 表名、sqlite3 的 .tables .schema、MySQL 的 SHOW TABLES; 等），SQL 语句以 ; 结尾。修改/删除数据的语句 danger 为 true。""",
    'pager': """less/man 分页器：只能按键操作。cmd 用 /关键词 表示搜索；翻页、跳转、退出等用以 # 开头的快捷键说明（如 "# 快捷键：q 退出，G 跳到末尾"）。""",
    'monitor': """系统监视器（htop/btop/top）：基本靠按键操作，用以 # 开头的快捷键说明（如 "# 快捷键：F6 选择排序列，F9 结束进程"）；需要查询时可在 desc 里建议退出后用 shell 命令。""",
    'lazygit': """Git TUI（lazygit/gitui/tig）：主要靠按键操作，用以 # 开头的快捷键说明；需要 git 命令时在 desc 里说明要退出或在其他窗格执行。""",
    'filemgr': """终端文件管理器（yazi/ranger/lf/nnn/mc）：主要靠按键操作，用以 # 开头的快捷键说明；ranger/lf 可用 : 开头的命令，yazi 用 : 或 ; 运行 shell 命令。""",
    'tmux': """tmux/zellij：前台是终端复用器，里面通常还是 shell。shell 命令照常给；tmux 自身操作用 # 开头的快捷键说明（前缀键默认 Ctrl+B）。""",
}

# 能用 shell 前缀实测核对的 TUI：它们的 ! 命令在本机 Git Bash 里执行
TUI_BASH_PREFIX = {'claude', 'pi'}


def describe_tui(ctx):
    tui = ctx.get('tui') or {}
    if not tui:
        return ''
    label = tui.get('label') or tui.get('id') or '未知程序'
    if tui.get('shell_prefix'):
        shell_rule = (f'以 {tui["shell_prefix"]} 开头，例如 "{tui["shell_prefix"]} git status"；'
                      '命令本身要符合上面【环境信息】里的系统和 shell。')
    elif tui.get('id') == 'other':
        shell_rule = ('这个程序（' + label + '）不一定接受 shell 命令；如果用户要的是 shell 命令，照常给出，'
                      '并在 desc 里提醒“需要先退出当前程序或在另一个窗格执行”。')
    else:
        shell_rule = '这个程序里一般不能直接运行 shell 命令，按下面的说明给出它自己的写法。'
    guide = TUI_GUIDE.get(tui.get('id'), '')
    if tui.get('id') == 'other':
        guide = f'前台程序是 {label}' + (f'，命令行：{redact_line(tui["argv"])}' if tui.get('argv') else '') + \
                '。结合屏幕内容判断它接受什么输入。'
    text = ASK_TUI_RULES.format(label=label, shell_rule=shell_rule, guide=guide)
    if tui.get('chain'):
        text += f'\n- 进程链：{tui["chain"]}'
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


# 本机 bash 下逐个实测的常见 Linux 命令（Git for Windows 只带了精简版 MSYS2）
LINUX_COMMANDS = [
    'ls', 'cat', 'grep', 'sed', 'awk', 'find', 'xargs', 'sort', 'uniq', 'wc', 'head', 'tail', 'cut', 'tr', 'diff',
    'du', 'df', 'stat', 'file', 'tree', 'less', 'vim', 'nano', 'tar', 'gzip', 'xz', 'zstd', 'unzip', 'zip', '7z',
    'curl', 'wget', 'ssh', 'scp', 'rsync', 'ping', 'nslookup', 'dig', 'traceroute', 'nc', 'netstat', 'ss', 'ip',
    'ifconfig', 'ps', 'top', 'htop', 'free', 'uptime', 'kill', 'pkill', 'pgrep', 'killall', 'lsof', 'watch',
    'tmux', 'jq', 'base64', 'sha256sum', 'md5sum', 'xxd', 'bc', 'make', 'sudo', 'systemctl', 'journalctl',
    'crontab', 'uname', 'whoami', 'hostname', 'date', 'tee', 'realpath', 'cygpath', 'iconv', 'perl',
]
# bash 内建命令和关键字：不在 PATH 上也能用（261102 由 zsh 的清单改来，去掉 bash 没有的 print、whence、noglob、nocorrect）
SHELL_BUILTINS = {
    'cd', 'echo', 'printf', 'export', 'source', '.', 'alias', 'type', 'which', 'test', '[', '[[',
    'read', 'kill', 'time', 'exec', 'eval', 'true', 'false', 'history', 'fc', 'jobs', 'fg', 'bg', 'pwd', 'set',
    'unset', 'local', 'for', 'while', 'until', 'if', 'then', 'else', 'elif', 'fi', 'do', 'done', 'case', 'esac',
    'function', 'return', 'exit', 'wait', 'ulimit', 'umask', 'command', 'builtin', 'shopt', 'bind', 'complete',
    'pushd', 'popd', 'dirs', 'let', 'declare', 'typeset', 'trap', 'shift', 'break', 'continue', '{', '}', '(', ')',
}
def find_git_root():
    """Git for Windows 的安装目录：默认的 Program Files，或者装在用户目录（不用管理员权限的装法）。"""
    for root in (os.path.join(os.environ.get('ProgramFiles', r'C:\Program Files'), 'Git'),
                 os.path.join(os.environ.get('LOCALAPPDATA', ''), 'Programs', 'Git')):
        if os.path.isfile(os.path.join(root, 'bin', 'bash.exe')):
            return root
    return r'C:\Program Files\Git'


GIT_ROOT = find_git_root() if os.name == 'nt' else ''
# 找得到、但不能用的命令
FAKE_COMMANDS = {
    'sudo',      # Windows 11 自带 sudo.exe，但默认没有在设置里打开
    'python3',   # 微软商店的空壳（WindowsApps\python3.exe），运行没有输出、返回 49
}

# 本机 bash 窗格的写法（261106 起 bash 优先，规则和 ~/.claude/CLAUDE.md 的“命令行”一节一致）
LOCAL_BASH_RULES = [
    '- 本机 bash 的写法，按优先顺序选：',
    '  1. 先用 bash 和 GNU 工具。MSYS2 有 /proc：内存 grep -E "^(Mem|Swap)" /proc/meminfo（没有 MemAvailable 这一项），'
    '开机时长 uptime，CPU 核数 nproc，CPU 型号 grep -m1 "model name" /proc/cpuinfo，进程列表 ps -W（包括 Windows 进程，'
    '但只有 PID 和路径，没有 CPU、内存占用；要按占用排序用 tasklist 或 pwsh）',
    '  2. 再用 Windows 自带命令：tasklist、taskkill、netstat -ano、ipconfig、systeminfo。它们的中文输出是 GBK 编码，'
    '接 grep、sort 等管道时先接 | iconv -f GBK -t UTF-8；wevtutil 的文本输出里夹着空字节（NUL），接 grep 时要写 grep -a，'
    '否则只显示 Binary file (standard input) matches；wmic 已经被 Windows 移除，不要用',
    "  3. 只有 Windows 专属、没有 POSIX 做法的操作（注册表、服务、计划任务、WMI/CIM、网卡设置、事件日志、ACL 等），"
    "才写 pwsh -NoProfile -Command '...'。外层必须用单引号：放在双引号里，$_、$x 会先被 bash 展开；"
    'PowerShell 里面的字符串改用双引号，如 @{n="MB";e={$_.WS/1MB}}。用 pwsh（PowerShell 7），不用 powershell。'
    'pwsh 的输出接管道时也是 GBK，同样先接 | iconv -f GBK -t UTF-8',
]

PATHCONV_ON_RULES = [
    '- 设置了 MSYS_NO_PATHCONV=1：Windows 命令的开关一律单斜杠（taskkill /F /PID 123、tasklist /fi "imagename eq x.exe"），'
    '写 //F 会报“无效语法”',
    '- 路径：MSYS 工具（ls、grep、sed、find、tar、ssh、scp）认 /c/Users/... 和 C:/Users/...；'
    '原生 Windows 程序（python、node、git、curl、cargo、docker 等 .exe）只写 C:/Users/...，'
    '/c/xx、/tmp、/dev/null 会原样传过去，被当成当前盘符下的路径；作为参数传给它们的空设备写 NUL（如 curl -o NUL）。'
    'bash 自己的重定向不受影响，照常写 >/dev/null、2>&1，不要写 >NUL',
]
PATHCONV_OFF_RULES = [
    '- 没有设置 MSYS_NO_PATHCONV：Git Bash 会把以 / 开头的参数当成路径改写，所以传给 Windows 命令的开关要写双斜杠'
    '（taskkill //F //PID 123、tasklist //fi "imagename eq x.exe"），单斜杠会被改成 C:/Program Files/Git/F 这样的路径',
    '- 路径：MSYS 工具（ls、grep、sed、find、tar、ssh、scp）认 /c/Users/... 和 C:/Users/...；'
    '原生 Windows 程序（python、node、git、curl 等 .exe）收到的 /c/xx、/tmp 参数会被自动转成 Windows 路径，'
    '但写在 --opt=/c/xx 或引号拼接里的不一定转，给它们路径时优先写 C:/Users/...。bash 自己的重定向照常写 >/dev/null、2>&1',
]
COMMON_BASH_RULES = [
    '- 传给原生 Windows 程序的参数里不要写中文：curl -w 的标签、PowerShell 的列名和输出文字一律用英文。'
    '中文参数会按系统代码页传进去，输出接到管道时变成乱码',
    '- 不要用 chcp 65001 或 PowerShell 的 [Console]::OutputEncoding 把输出改成 UTF-8：ping、wevtutil 会变成英文或仍输出 GBK，'
    '而且改动会留给之后的命令，那时再接 iconv 反而变成乱码',
]
JP_RULE = ('- 服务因为所在地区拒绝访问时（HTTP 451、restricted location、not available in your region，如币安），'
           '在命令前加 jp 走日本节点，如 jp curl ...；jp 只对 curl、python、node、git 这类读代理环境变量的程序有效')


def local_bash_rules(ctx):
    """本机 Git Bash 的写法。按这台电脑实际的情况给：有没有 pwsh、有没有 open、jp 这类自己装的脚本，
    窗格里设没设 MSYS_NO_PATHCONV（Lua 配置在环境信息里报 msys_no_pathconv，没报的按设了算）。"""
    rules = list(LOCAL_BASH_RULES)
    if not local_command_exists('pwsh'):
        rules = [r.replace('用 pwsh（PowerShell 7），不用 powershell。', '这台电脑没有 pwsh（PowerShell 7），用 powershell。')
                  .replace('pwsh -NoProfile', 'powershell -NoProfile').replace('pwsh 的输出', 'powershell 的输出')
                 for r in rules]
    rules += PATHCONV_ON_RULES if ctx.get('msys_no_pathconv', True) else PATHCONV_OFF_RULES
    rules += COMMON_BASH_RULES
    py = 'Python 用 python，不要用 python3（Windows 上常是微软商店的空壳）'
    if local_command_exists('open'):
        opener = '打开文件、文件夹或网址用 open <路径或网址>，不要用 start、explorer、Start-Process'
    else:
        slash = '/' if ctx.get('msys_no_pathconv', True) else '//'
        opener = (f'打开当前文件夹用 explorer .；打开别的文件、文件夹或网址用 cmd {slash}c start "" "<路径或网址>"'
                  '（路径先用 cygpath -w 转成 Windows 写法）')
    rules.append('- ' + py + '；' + opener)
    if local_command_exists('jp'):
        rules.append(JP_RULE)
    return rules

# pwsh/powershell 的 -Command 参数放在双引号里：bash 会先展开里面的 $_、$x，结尾的 \" 又会把引号转义掉，
# 所以只接受单引号写法
PWSH_DQ_RE = re.compile(r'(?i)(?:^|[\s(])(?:pwsh|powershell)(?:\.exe)?\s(?:[^"\']*?\s)?-(?:c|command)\s+"')


def pwsh_quote_problem(cmd):
    return bool(PWSH_DQ_RE.search(cmd))


_bashrc_names = None


def bashrc_names():
    """~/.bashrc 里定义的 alias 和函数（ll、la 等），在窗格里和命令一样能用。"""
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
    """按窗格里 PATH 的顺序查找命令（~/.bashrc 把 ucrt64 或 mingw64、usr/bin、~/bin 排在 Windows PATH 前面）。
    返回 'shell'（bash 内建、.bashrc 的 alias/函数）、'msys'（MSYS2 工具和 ~/bin 里的 bash 脚本，如 open、jp，
    认 /c/xx 这类路径）、'native'（原生 Windows 程序，参数里的 /dev/null、/tmp 会原样传过去）；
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
        # bash 只认无扩展名文件或自动补 .exe，不认 PATHEXT 里的 .com/.bat/.cmd（如 Windows 的 tree.com）；
        # 无扩展名的文件是 shell 脚本，由 bash 自己运行
        if os.path.isfile(base):
            return 'msys'
    # 只在 .bashrc 里定义的（ll、la 这类 alias）；ls、grep 这种同名 alias 上面已经按文件判断过
    return 'shell' if name in bashrc_names() else None


def local_command_exists(name):
    return command_kind(name) is not None


def split_segments(cmd, keep_sep=False):
    """按 | && || ; & 和 $( 切分命令，引号里的内容（如 pwsh -NoProfile -Command '... | Select-Object'）不切；
    2>&1、&>file 里的 & 是重定向，不切。keep_sep=True 时分隔符也作为单独的元素返回（偶数下标是命令段），
    ''.join() 能还原原命令。"""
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


# 写在程序前面的“外壳”：真正运行的是后面那个程序（jp 让这一条命令走日本节点）
CMD_WRAPPERS = ('time', 'command', 'nohup', 'exec', 'jp')


def segment_program(seg):
    """一段命令里真正运行的程序名；跳过 VAR=值 和 time、jp 这类外壳。变量、路径、占位符返回 None。"""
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
    """取出命令里每一段（管道、&&、;、$( )）的命令名，返回本机不存在的那些。"""
    missing = []
    for seg in split_segments(cmd):
        name = segment_program(seg)
        if name and not local_command_exists(name) and name not in missing:
            missing.append(name)
    return missing


# 作为参数的 /dev/null（前面不是 > 重定向）
DEVNULL_ARG_RE = re.compile(r'(^|[^\s>])(\s+)/dev/null(?=$|[\s;|&)])')


def fix_native_args(cmd):
    """原生 Windows 程序（curl、python、git…）参数里的 /dev/null 换成 NUL。MSYS_NO_PATHCONV=1 下 /dev/null 会原样
    传过去，curl -o /dev/null 报 (23)。bash 自己的 >/dev/null 重定向不动，MSYS 工具（ls、grep…）的参数也不动。"""
    pieces = split_segments(cmd, keep_sep=True)
    for i in range(0, len(pieces), 2):
        name = segment_program(pieces[i])
        if name and command_kind(name) == 'native':
            pieces[i] = DEVNULL_ARG_RE.sub(r'\1\2NUL', pieces[i])
    return ''.join(pieces)


def redact(text):
    """屏幕内容发送前脱敏：删掉可能含密钥的行，IP 换成 <IP>。"""
    out = []
    for line in text.splitlines():
        line = line.rstrip()
        if not line:
            continue
        if SECRET_RE.search(line):
            out.append('<该行可能含密钥，已省略>')
            continue
        out.append(IPV4_RE.sub('<IP>', line)[:200])
    return out


def win_path(cwd):
    """OSC 7 上报的 cwd 可能是 /C:/xx、C:/xx 或 /c/xx，统一成 Windows 路径。"""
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


# macOS 本机（12-02 起）：自带的是 BSD 工具，不是 GNU，也没有 /proc
MAC_TOOLS = ['brew', 'git', 'gh', 'python3', 'uv', 'node', 'npm', 'pnpm', 'deno', 'cargo', 'rustup', 'go',
             'java', 'cmake', 'rg', 'fd', 'jq', 'fzf', 'ffmpeg', 'docker', 'kubectl', 'ssh', 'curl', 'claude',
             'code', 'ollama', 'gsed', 'gdate', 'coreutils']
MAC_RULES = [
    '- macOS 自带的是 BSD 版命令，和 GNU/Linux 不一样：sed -i 要写成 sed -i \'\'；date 用 -v 加减时间（没有 -d）；'
    'stat 用 -f 格式（没有 -c）；没有 /proc、free、ss、ip、systemctl、journalctl',
    '- 常用写法：内存 vm_stat 和 sysctl -n hw.memsize；CPU sysctl -n machdep.cpu.brand_string、sysctl -n hw.ncpu；'
    '进程 ps aux、top -l 1 -n 10；监听端口 lsof -nP -iTCP -sTCP:LISTEN；服务 launchctl list、brew services list；'
    '系统日志 log show --last 10m；打开文件或网址 open；剪贴板 pbcopy、pbpaste',
    '- 装软件用 Homebrew（brew install）；Python 用 python3（没有 python 命令）',
]


def mac_which(name):
    """从 WezTerm 启动时 PATH 可能不含 Homebrew，补上常见目录再找。"""
    import shutil
    extra = ['/opt/homebrew/bin', '/usr/local/bin', os.path.join(HOME, '.cargo', 'bin'), os.path.join(HOME, '.local', 'bin')]
    path = os.pathsep.join([os.environ.get('PATH', '')] + extra)
    return shutil.which(name, path=path)


def describe_macos(ctx, lines):
    import platform
    proc = os.path.basename(ctx.get('process') or '').lower()
    shell = proc if proc in ('zsh', 'bash', 'sh', 'fish') else os.path.basename(os.environ.get('SHELL', 'zsh'))
    lines.append(f'- 位置：macOS 本机（macOS {platform.mac_ver()[0]}，{platform.machine()}），不是 Linux 服务器，也不是 Windows')
    lines.append(f'- shell：{shell}' + ('（macOS 默认 shell）' if shell == 'zsh' else ''))
    lines += MAC_RULES
    if proc and not ctx.get('tui') and proc not in ('zsh', 'bash', 'sh', 'fish', '-zsh', 'login'):
        lines.append(f'- 注意：当前窗格前台正在运行 {proc}，不是 shell 提示符')
    lines.append('- 已安装的工具：' + ', '.join(t for t in MAC_TOOLS if mac_which(t)))
    lines.append(f'- 语言：LANG={os.environ.get("LANG", "未设置")}')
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
        shell = 'PowerShell 7（pwsh），用 PowerShell 语法'
    else:
        shell = 'Git Bash（Git for Windows 自带的 bash，MSYS2 运行时），这是本机默认 shell'
    lines.append(f'- 位置：Windows 本机（Windows {platform.release()} build {build}，x64），不是 Linux 服务器')
    lines.append(f'- shell：{shell}')
    if ctx.get('env') != 'pwsh':
        have = [c for c in LINUX_COMMANDS if local_command_exists(c)]
        missing = [c for c in LINUX_COMMANDS if c not in have]
        lines.append('- 注意：这是 Git for Windows 精简版 MSYS2，不是完整 Linux，很多 Linux 命令没有')
        lines.append('- 已实测存在的常用命令：' + ' '.join(have))
        lines.append('- 已实测【不存在】的命令（绝对不要使用）：' + ' '.join(missing))
        lines += local_bash_rules(ctx)
    # 有 tui 时由 describe_tui 说明（这时 process 可能只是 TUI 临时起的子进程，如 Claude Code 跑命令的 bash）
    if proc and not ctx.get('tui') and not proc.startswith(('bash', 'sh', 'pwsh', 'powershell')):
        lines.append(f'- 注意：当前窗格前台正在运行 {proc}，不是 shell 提示符')
    lines.append('- 已安装的工具：' + ', '.join(t for t in LOCAL_TOOLS if local_command_exists(t)))
    tz = '- 时区：' + local_time_text()
    if ctx.get('env') != 'pwsh':
        tz += ('。Git for Windows 没有 zoneinfo，临时换时区只能用 POSIX 写法（如 TZ=UTC0、TZ=JST-9），'
               '不要写 TZ=Asia/Shanghai 这类名字')
    lines.append(tz)
    if ctx.get('lang'):
        lines.append(f'- 语言：LANG={ctx["lang"]}')

    describe_cwd(ctx, lines)


def describe_cwd(ctx, lines):
    cwd = win_path(ctx.get('cwd')) if os.name == 'nt' else ctx.get('cwd')
    if cwd and os.path.isdir(cwd):
        lines.append(f'- 当前目录：{cwd}')
        try:
            entries = sorted(os.listdir(cwd))
        except OSError:
            entries = []
        kinds = sorted({v for k, v in PROJECT_MARKERS.items() if k in entries})
        if kinds:
            lines.append('- 当前目录项目类型：' + ', '.join(kinds))
        branch = git_branch(cwd)
        if branch:
            lines.append(f'- git 仓库，当前分支：{branch}')
        shown = [e + ('/' if os.path.isdir(os.path.join(cwd, e)) else '') for e in entries[:40]]
        if shown:
            lines.append('- 当前目录内容（前 40 项）：' + '  '.join(shown) + (' …' if len(entries) > 40 else ''))
    elif cwd:
        lines.append(f'- 当前目录：{cwd}')


def describe_remote(ctx, lines):
    ssh = ctx.get('ssh') or {}
    if ssh:
        lines.append(f'- 位置：通过 WezTerm SSH Domain 连接的远程服务器（{ctx.get("domain")}，登录用户 {ssh.get("user", "?")}）')
    else:
        lines.append('- 位置：远程 Linux/Unix 服务器（从本机终端 ssh 连接）')
    env_var = (ctx.get('user_vars') or {}).get('WEZ_ENV')
    if env_var:
        kv = dict(item.split('=', 1) for item in env_var.split(';') if '=' in item)
        names = {'os': '系统', 'arch': '架构', 'user': '当前用户', 'shell': 'shell', 'pkg': '包管理器',
                 'init': '服务管理', 'tools': '已安装的工具', 'host': '主机名', 'lang': '语言（LANG）',
                 'tz': 'shell 时区（TZ）', 'systz': '系统时区（cron、systemd、日志按它记录）'}
        for k, label in names.items():
            if kv.get(k):
                lines.append(f'- {label}：{kv[k]}')
        if kv.get('uid') == '0':
            lines.append('- 当前是 root，命令不要加 sudo')
    else:
        lines.append('- 服务器未上报系统信息，请根据屏幕输出（提示符、登录信息）推断系统与用户；推断不出时按 Debian 13 处理')
    if ctx.get('cwd'):
        lines.append(f'- 当前目录：{ctx["cwd"]}')


def build_env_text(ctx, screen_lines=40):
    lines = []
    if ctx.get('env') == 'linux':
        describe_remote(ctx, lines)
    else:
        describe_local(ctx, lines)
    if ctx.get('title'):
        lines.append(f'- 窗格标题：{IPV4_RE.sub("<IP>", ctx["title"])}')

    screen = redact(ctx.get('screen') or '')[-screen_lines:]
    if screen:
        lines += ['', '【屏幕最近输出（已脱敏，最后一行通常是当前提示符）】'] + screen

    snippets = ctx.get('snippets') or []
    if snippets:
        lines += ['', '【用户收藏的命令（分组 | 名称 | 命令）】']
        lines += [f'{s.get("group")} | {s.get("name")} | {s.get("cmd")}' for s in snippets[:80]]
    return '\n'.join(lines)


QUOTE_BAD = 'pwsh 的 -Command 用了双引号'


def check_commands(ctx, raw):
    """核对 AI 给的命令。本机 bash 可以实地核对命令是否存在；远程和 PowerShell 无法核对，原样返回。
    在 TUI 里：只核对会在本机 Git Bash 执行的 ! 命令；斜杠命令、# 快捷键说明、提示词都不核对。
    返回 (能用的命令, {剔除的命令: [问题]})。"""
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
            if fixed != check:   # 能确定怎么改的直接改好（保留 TUI 的 ! 前缀）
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
    """把剔除的原因写成给 AI 的提醒，让它重答一次。"""
    problems = {p for ps in bad.values() for p in ps}
    notes = []
    names = sorted(problems - {QUOTE_BAD})
    if names:
        notes.append(f'你用了本机不存在的命令 {", ".join(names)}，已实测不可用，'
                     '请只用环境信息里确认存在的命令或 Windows 自带命令')
    if QUOTE_BAD in problems:
        notes.append("pwsh 的 -Command 参数放在了双引号里，里面的 $ 会先被 bash 展开、结尾的 \\\" 会把引号转义掉，"
                     "外层必须改成单引号 pwsh -NoProfile -Command '...'，PowerShell 里面的字符串用双引号；"
                     "能用 bash 或 Windows 自带命令做到的，就不要用 pwsh")
    return '（注意：上一轮的候选不能用：' + '；'.join(notes) + '。请重新回答。）'


def lang_hint_for(query, field):
    """回答语言跟随提问：不含中文字符就当英文提问（只写在 system 里时模型常忽略，所以在用户消息末尾再明确一次）。"""
    if not re.search(r'[㐀-鿿]', query):
        return f'\n\n(Write {field} in English.)'
    return f'\n\n（{field} 用标准简体中文。）'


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
    lang_hint = lang_hint_for(args.query, 'every "desc"' if not re.search(r'[㐀-鿿]', args.query) else 'desc')

    def ask_once(query):
        result = chat(cfg, cfg['model'], system, query + lang_hint, max_tokens=1500, effort='low', timeout=40)
        return check_commands(ctx, result.get('commands', []))

    commands, bad = ask_once(args.query)
    if bad and len(commands) < 2:
        # 候选被剔除太多：把实测结果反馈给 AI 重答一次
        feedback = f'{args.query}\n\n' + retry_note(bad)
        retry, bad2 = ask_once(feedback)
        commands += [c for c in retry if c['cmd'] not in {x['cmd'] for x in commands}]
        bad.update(bad2)
    if args.debug and bad:
        print('剔除：' + json.dumps(bad, ensure_ascii=False), file=sys.stderr)
    return {'ok': True, 'commands': commands, 'dropped': len(bad)}


# ---------------------------------------------------------------- chat（侧边栏 AI 视图，261202）

CHAT_SYSTEM = """你是 WezTerm 终端右侧侧边栏里的 AI 助手，和用户多轮对话，帮用户在左边的终端里把事情做完。
你给的命令会显示成卡片，用户点“运行”后直接在左边终端执行（自动回车），跑完后侧边栏会自动把屏幕输出发回给你，你接着判断下一步。
带 <尖括号> 占位的命令不会直接运行，只填进输入行让用户改；danger 为 true 的命令要用户再点一次才运行。所以能确定的参数直接写进命令，别用占位。
【环境信息】和【屏幕最近输出】是用户这次发消息时，从左边终端当前窗格实时采集的：
- 用户可能已经执行了你上一轮给的命令。先看【屏幕最近输出】里的结果，判断成功还是失败：失败就说明原因并给出修正命令；成功就接着给下一步；事情已经做完就直接说，不要硬凑命令。
- 系统/发行版决定包管理器和服务管理方式（apt/dnf/pkg/nix…、systemd 与否）。
- Windows 本机默认是 Git Bash：给 bash 写法，优先用 bash 和 GNU 工具，按【环境信息】里“本机 bash 的写法”选择；只有窗格本身是 PowerShell 时才给 PowerShell 语法。
- macOS 本机：给 zsh/bash 写法，用 macOS 自带的 BSD 命令和 Homebrew，按【环境信息】里的 macOS 写法选择。
- 当前用户是 root 时不要加 sudo；非 root 需要提权时加 sudo。
- 优先使用环境里已安装的工具；需要的工具没装时，先给使用已有工具的替代写法，再给安装命令。
- 【用户收藏的命令】里有合适的，优先采用用户的写法。
- 用户本机时区 {tz}：“今天”“最近一小时”等时间按这个时区理解。

【环境信息】
{env}

回答要求：
- reply：直接回答，纯文本，可以分几行；不用 Markdown 标记（不要 **、#、```、表格）。一般不超过 150 字，解释报错时把原因说清楚。语言跟随用户：用英文提问就用英文；其他情况用标准简体中文（中国大陆/新加坡规范用词，不用台湾用语）。
- commands：0~3 条，按执行顺序排；只是解释、闲聊或者事情已经做完时给空数组。cmd 是单行命令（多步用 && 连接），需要用户填写的部分用 <尖括号> 占位；desc 一句话说明，中文不超过 30 字；danger：删除数据、覆盖文件、停服务、重启、改权限等不可逆操作时为 true。
- 只输出 JSON：{{"reply":"...","commands":[{{"cmd":"...","desc":"...","danger":false}}]}}"""

CHAT_HISTORY = 16   # 最多带上之前的几条消息


def chat_history(messages):
    """WezTerm 记的对话 → API 的 messages。AI 的回答原样还原成它当时输出的 JSON，让它保持同样的格式。"""
    out = []
    for m in (messages or [])[-CHAT_HISTORY:]:
        if m.get('role') == 'user':
            out.append({'role': 'user', 'content': str(m.get('content', ''))})
        elif m.get('role') == 'assistant':
            out.append({'role': 'assistant', 'content': json.dumps(
                {'reply': m.get('reply', ''), 'commands': m.get('commands', [])}, ensure_ascii=False)})
    # 两条 user 不能挨着（上一次出错没有回答时会这样）：合并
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
    cfg = load_config()
    ctx = req.get('ctx') or {}
    ctx.setdefault('env', 'macos' if IS_MAC else 'gitbash')
    query = str(req.get('query', '')).strip()
    if not query:
        raise RuntimeError('问题是空的')
    env_text = build_env_text(ctx, screen_lines=80)
    system = CHAT_SYSTEM.format(env=env_text, tz=local_time_text())
    tui_text = describe_tui(ctx)
    if tui_text:
        # ASK_TUI_RULES 说的是 cmd 字段，chat 的命令也在 commands[].cmd 里，规则照样适用
        system += '\n' + tui_text
    if args.debug:
        print(system, file=sys.stderr)
    user = query
    filled = [str(c) for c in (req.get('filled') or []) if str(c).strip()]
    if filled:
        user += '\n\n（上一轮我把这些命令填进了终端：' + '；'.join(filled[-5:]) + '。执行结果看【屏幕最近输出】。）'
    ran = [str(c) for c in (req.get('ran') or []) if str(c).strip()]
    if ran:
        user += '\n\n（刚才在终端运行了：' + '；'.join(ran[-5:]) + '。执行结果看【屏幕最近输出】。）'
    user += lang_hint_for(query, 'reply 和 desc')
    history = chat_history(req.get('messages'))

    def chat_once(text):
        result = chat(cfg, cfg['model'], system, text, max_tokens=2000, effort='low', timeout=60, history=history)
        if not isinstance(result, dict):
            raise RuntimeError('AI 返回的 JSON 不是对象')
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
        raise RuntimeError('AI 没有给出回答')
    return {'ok': True, 'reply': reply, 'commands': commands[:5], 'dropped': len(bad)}


# ---------------------------------------------------------------- analyze

def read_history():
    """本机 ~/.bash_history（261103 卸载 zsh 后只有这一份；# 开头的是 HISTTIMEFORMAT 的时间戳行）。"""
    lines = []
    bash = os.path.join(HOME, '.bash_history')
    if os.path.exists(bash):
        with open(bash, encoding='utf-8', errors='replace') as f:
            lines += [l for l in f.read().splitlines() if not l.startswith('#')]
    # zsh（macOS 默认）：扩展格式的行是 “: 时间:0;命令”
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


ANALYZE_SYSTEM = """你帮用户整理终端常用命令，生成命令面板的分组。
{who}
输入是用户的命令历史（已脱敏，IP 替换为 <IP>）及出现次数，以及在命令面板里选用过的命令。

要求：
- 找出真正常用、值得收藏的命令，按用途分 3~8 组，每组 3~15 条；忽略 cd/ls/clear/exit 这类过于简单的命令和明显的打错。
- 相似命令合并成通用写法，变化部分用 <尖括号> 占位（如 docker logs -f <容器名>）。
- 用户已有的手写命令（下面列出）不要重复收录。
- group：简体中文分组名，以“AI·”开头；env：适用环境数组，取值 linux / gitbash / pwsh / macos，通用命令可省略。
- name：简体中文简短名称（≤12 字）；run：只读且无需填参数的命令为 true，其余为 false。
- 只输出 JSON：{"groups":[{"group":"AI·...","env":["linux"],"items":[{"name":"...","cmd":"...","run":false}]}],
  "summary":"用 2~4 句简体中文总结用户的命令使用习惯和建议"}"""


def lua_str(s):
    s = s.replace('\\', '\\\\').replace('"', '\\"').replace('\r', '\\r').replace('\n', '\\n')
    return '"' + s + '"'


def write_ai_snippets(groups, summary):
    out = [
        '-- 由 snip_ai.py analyze 自动生成，请勿手改（下次分析会覆盖）',
        f'-- 生成时间：{time.strftime("%Y-%m-%d %H:%M:%S")}',
    ]
    for line in (summary or '').splitlines():
        out.append('-- ' + line)
    out.append('return {')
    for g in groups:
        env = [e for e in g.get('env') or [] if e in VALID_ENVS]
        env_part = (', env = { ' + ', '.join(lua_str(e) for e in env) + ' }') if env else ''
        out.append(f'  {{ group = {lua_str(str(g.get("group", "AI·未命名")))}{env_part}, items = {{')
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
    print('读取命令历史…')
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
    print(f'历史 {len(raw)} 行，去重后 {len(counter)} 条，跳过噪声或可能含密钥的 {dropped} 行；面板使用记录 {sum(usage.values())} 次')
    if not top and not usage:
        print('没有可分析的命令。')
        return {'ok': False, 'error': 'empty'}

    existing = ''
    if os.path.exists(USER_SNIPPETS_FILE):
        with open(USER_SNIPPETS_FILE, encoding='utf-8') as f:
            # cmd 可能写成 '...'、"..." 或 [[...]]
            existing = '\n'.join(m.group(2) if m.group(1) else m.group(3) for m in
                                 re.finditer(r"cmd\s*=\s*(?:(['\"])(.*?)\1|\[\[(.*?)\]\])", f.read(), re.S))

    parts = ['## 本机命令历史（次数\t命令）'] + [f'{n}\t{c}' for c, n in top]
    parts += ['', '## 命令面板使用记录（次数\t环境\t命令）'] + [f'{n}\t{e}\t{c}' for (e, c), n in usage.most_common(200)]
    parts += ['', '## 用户已有的手写命令（不要重复）', existing]

    payload = '\n'.join(parts)
    with open(os.path.join(AI_DIR, 'last_payload.txt'), 'w', encoding='utf-8', newline='\n') as f:
        f.write(payload)
    print(f'将发送 {len(top)} 条历史命令 + {len(usage)} 条面板记录到 {service_name(cfg)}（{cfg["analyze_model"]}）'
          f'（内容已存 ~/.wezterm-ai/last_payload.txt，可先检查）')
    if args.pause:
        try:
            input('按 Enter 继续，Ctrl+C 取消… ')
        except (KeyboardInterrupt, EOFError):
            print('\n已取消。')
            return {'ok': False, 'error': 'cancelled'}

    print(f'调用 {cfg["analyze_model"]} 分析中（通常 20~60 秒）…')
    t = time.time()
    who = ('用户环境：macOS 本机（zsh）+ 可能经 SSH 连接的 Linux 服务器。本机命令用 zsh/bash 写法和 macOS 自带的 BSD 工具。'
           if IS_MAC else
           '用户环境：Windows 本机（默认 shell 是 Git Bash，MSYS2 运行时）+ 可能经 SSH 连接的 Linux 服务器。\n'
           "本机命令一律用 bash 写法；只有 Windows 专属操作才用 pwsh -NoProfile -Command '...'（外层单引号）。")
    result = chat(cfg, cfg['analyze_model'], ANALYZE_SYSTEM.replace('{who}', who), payload,
                  max_tokens=16000, effort='high', timeout=300)
    groups = result.get('groups') or []
    write_ai_snippets(groups, result.get('summary', ''))
    print(f'完成（{time.time() - t:.0f} 秒）：生成 {len(groups)} 个分组，'
          f'{sum(len(g.get("items", [])) for g in groups)} 条命令 → {AI_SNIPPETS_FILE}')
    if result.get('summary'):
        print('\n习惯总结：\n' + result['summary'])
    return {'ok': True}


# ---------------------------------------------------------------- settings
# 261115：标签栏右上角齿轮 → AI 设置。WezTerm 调用这几个子命令，stdout 输出一行 JSON。
# 只改 .env 里对应的那一行，其他行（注释、密钥）原样保留；换 API Key 前先备份 .env。

def env_file_path():
    cfg = {}
    if os.path.exists(CONFIG_FILE):
        with open(CONFIG_FILE, encoding='utf-8') as f:
            cfg = json.load(f)
    return cfg.get('env_file') or DEFAULT_ENV_FILE


def list_models(cfg):
    return sorted(m['id'] for m in api_request(cfg, '/models').get('data', []) if m.get('id'))


def check_connection(cfg):
    """测试接口地址、key 和模型能不能用：先取模型列表；这家没有 /models 的话，发一句很短的对话。"""
    start = time.time()
    try:
        models = list_models(cfg)
    except ApiError as e:
        if e.code not in (404, 405):
            raise
        models = None
    if models is None:
        post_chat(cfg, {'model': cfg['model'], 'messages': [{'role': 'user', 'content': 'ping'}],
                        'max_tokens': 16}, 30)
        model_ok = True
    else:
        model_ok = cfg['model'] in models if models else True
    return {'ms': round((time.time() - start) * 1000), 'models': models or [], 'model': cfg['model'],
            'model_ok': model_ok, 'analyze_model': cfg['analyze_model'],
            'analyze_ok': (cfg['analyze_model'] in models) if models else True}


def key_tail(key):
    """只显示开头 3 个和最后 4 个字符，例如 sk-…a1b2；不带括号，括号由显示它的地方加。"""
    return key[:3] + '…' + key[-4:] if len(key) > 12 else '太短，可能填错了'


def set_env_values(path, updates):
    """把 .env 里 NAME=... 这几行换成新值（值是 None 就删掉这一行），没有的追加在末尾；原来的换行符和其他行不变。
    先写临时文件再替换，写到一半出错也不会把唯一一份 .env 弄坏。"""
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
    """新写的文件（临时文件、备份）权限和原来的 .env 一样，原来只有自己能读的就还是只有自己能读。"""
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
    cfg = load_config()
    return {'ok': True, 'models': list_models(cfg), 'model': cfg['model'], 'analyze_model': cfg['analyze_model']}


def cmd_test(args):
    cfg = load_config()
    return dict(check_connection(cfg), ok=True, key=key_tail(cfg['api_key']))


def cmd_set(args):
    """改设置。只要格式对就保存，保存后用新设置测一次连接，结果一起返回：
    换接口要改三项，一项一项保存，中间那几步本来就连不上，不能因为测不通就不让存。"""
    path = env_file_path()
    updates = {}
    if args.reset:
        for names in ENV_KEYS.values():
            for name in names:
                updates[name] = None
    if args.base_url is not None:
        url = norm_url(args.base_url)
        if not re.fullmatch(r'https?://[^\s/]+(/\S*)?', url):
            raise RuntimeError('接口地址要以 http:// 或 https:// 开头，例如 https://api.deepseek.com')
        updates['AI_BASE_URL'] = url
    if args.model is not None:
        model = args.model.strip()
        if not re.fullmatch(r'\S+', model):
            raise RuntimeError('模型名不能有空格，例如 deepseek-flash、gpt-4o-mini')
        updates['AI_MODEL'] = model
    if args.analyze_model is not None:
        updates['AI_ANALYZE_MODEL'] = args.analyze_model.strip() or None
    if args.api_key_file:
        # 新 Key 由 WezTerm 写在临时文件里传过来（不放命令行参数），读完就删
        with open(args.api_key_file, encoding='utf-8') as f:
            key = f.read().strip()
        os.remove(args.api_key_file)
        if not re.fullmatch(r'[\x21-\x7e]{3,}', key):
            raise RuntimeError('这不像 API Key：应该是一串没有空格的英文字母、数字和符号')
        updates['AI_API_KEY'] = key
    if not updates:
        raise RuntimeError('没有要改的设置')
    if os.path.exists(path):
        if args.api_key_file or args.reset:
            backup = path + '.bak-' + time.strftime('%Y-%m-%d-%H%M')
            with open(path, 'rb') as src, open(backup, 'wb') as dst:
                dst.write(src.read())
            keep_private(backup, path)
    elif not args.reset:
        # 第一次改：建 .env，只有自己能读
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, 'w', encoding='utf-8', newline='\n') as f:
            f.write('# WezTerm AI 助手的设置（OpenAI 兼容接口），由设置页写入；没写的项用程序自带的默认值\n')
        if os.name != 'nt':
            os.chmod(path, 0o600)
    if os.path.exists(path):
        set_env_values(path, updates)
    cfg = load_config(require_key=False)
    result = settings_result(cfg)
    try:
        load_config()   # 缺地址、key 或模型时，报的就是缺哪一项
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
    a.add_argument('--ctx', help='WezTerm 写入的环境 JSON 文件（读后删除）')
    a.add_argument('--debug', action='store_true', help='把发给 AI 的环境信息打印到 stderr')
    a.add_argument('query')
    c = sub.add_parser('chat', help='侧边栏 AI 视图的多轮对话（261202）')
    c.add_argument('--req', required=True, help='WezTerm 写入的请求 JSON 文件（读后删除）')
    c.add_argument('--debug', action='store_true', help='把 system 提示打印到 stderr')
    an = sub.add_parser('analyze')
    an.add_argument('--pause', action='store_true', help='发送前确认、结束后等待按键（在 WezTerm 新标签页里运行时用）')
    # AI 设置（261115，标签栏齿轮按钮用）
    sub.add_parser('settings', help='当前设置：接口地址、模型、API Key 末 4 位、是不是默认的')
    sub.add_parser('models', help='接口现在能用的模型')
    sub.add_parser('test', help='测试连接：取一次模型列表；接口没有 /models 就发一句很短的对话')
    st = sub.add_parser('set', help='改 .env 里的接口地址、模型或 API Key，改完测一次连接')
    st.add_argument('--base-url')
    st.add_argument('--model')
    st.add_argument('--analyze-model', help='空字符串表示跟问答模型一样')
    st.add_argument('--api-key-file', help='新 API Key 所在的临时文件（读后删除）')
    st.add_argument('--reset', action='store_true', help='删掉自己设的项，回到程序自带的默认接口')
    args = p.parse_args()

    json_modes = {'ask': cmd_ask, 'chat': cmd_chat, 'settings': cmd_settings, 'models': cmd_models,
                  'test': cmd_test, 'set': cmd_set}
    if args.mode in json_modes:
        try:
            print(json.dumps(json_modes[args.mode](args), ensure_ascii=False))
        except Exception as e:  # 给 Lua 端统一的错误格式
            print(json.dumps({'ok': False, 'error': str(e)}, ensure_ascii=False))
    else:
        code = 0
        try:
            cmd_analyze(args)
        except Exception as e:
            print(f'分析失败：{e}')
            code = 1
        if args.pause:
            try:
                input('\n按 Enter 关闭… ')
            except (KeyboardInterrupt, EOFError):
                pass
        sys.exit(code)


if __name__ == '__main__':
    main()
