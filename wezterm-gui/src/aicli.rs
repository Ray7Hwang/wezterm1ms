//! The AI of WezTerm, built into the program (261216): `wezterm-gui __ai <command>`.
//!
//! Until 261216 this was snip_ai.py, run by the Python of the user, which a
//! lot of people don't have. It is the same code, commands and JSON written
//! in Rust, so that all it takes is an API key.
//!
//!   __ai chat --req FILE
//!       The conversation of the sidebar: FILE is the JSON that WezTerm wrote
//!       (question, conversation so far, the pane), removed once read; prints
//!       {"ok": true, "reply": "...", "commands": [{"cmd", "desc", "danger"}]}
//!   __ai ask --env linux|gitbash|pwsh|macos [--cwd PATH] [--ctx FILE] [--] QUERY
//!       Alt+S: a request in words → commands, prints {"ok": true, "commands": [...]}
//!   __ai analyze [--pause]
//!       Collects the commands one uses often from the history of the shell
//!       into ~/.wezterm-ai/snippets_ai.lua; prints for a person to read
//!   __ai models | test | legacy
//!       The settings: the models of the service, a test of the connection,
//!       and what used to be in ~/.wezterm-ai/.env
//!
//! Failures of the JSON commands are {"ok": false, "error": "...", "code": "setup"?},
//! code being "setup" when the AI is missing an address, a key or a model.
//!
//! The service is any with the OpenAI API (POST {base_url}/chat/completions,
//! GET {base_url}/models). What to use comes from the block “AI services” of
//! the config file (WEZTERM_CONFIG_FILE, or ~/.wezterm.lua), written by the
//! settings; without that block, from ~/.wezterm-ai/.env like before 261215.
//! HTTP and TLS are done here (ureq, rustls with the root certificates built
//! in), nothing of the system is needed. The requests use the proxy of the
//! environment (HTTPS_PROXY and so on), or else the proxy set in the system
//! (only read, like Python's urllib did), so that Clash and the like work.

use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const COMMAND: &str = "__ai";

const IS_MAC: bool = cfg!(target_os = "macos");

fn home() -> PathBuf {
    config::HOME_DIR.clone()
}

fn ai_dir() -> PathBuf {
    home().join(".wezterm-ai")
}

// ---------------------------------------------------------------- language

/// en, zh-TW or zh-CN: what the settings saved, or what the sidebar asked in
static LANG: Mutex<String> = Mutex::new(String::new());

fn read_language() -> String {
    let file = std::env::var_os("WEZTERM_THEME_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".wezterm-theme.json"));
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|v| v.get("language").and_then(|l| l.as_str()).map(str::to_string))
        .unwrap_or_default()
}

pub(crate) fn t(en: &str, tw: &str, cn: &str) -> String {
    let lang = LANG.lock().unwrap();
    match lang.as_str() {
        "zh-TW" => tw,
        "zh-CN" => cn,
        _ => en,
    }
    .to_string()
}

// ---------------------------------------------------------------- errors

enum AiError {
    /// The AI isn't set up yet: WezTerm offers to open the settings
    Setup(String),
    /// The service answered with an HTTP error
    Api { code: u16, body: String, text: String },
    Other(String),
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            AiError::Setup(s) | AiError::Other(s) => f.write_str(s),
            AiError::Api { text, .. } => f.write_str(text),
        }
    }
}

impl From<String> for AiError {
    fn from(s: String) -> Self {
        AiError::Other(s)
    }
}

type R<T> = Result<T, AiError>;

fn other<T>(s: impl Into<String>) -> R<T> {
    Err(AiError::Other(s.into()))
}

fn no_key() -> AiError {
    AiError::Setup(t(
        "The AI needs an API key. Open the settings (the gear at the bottom of the sidebar), \
         pick a service under “AI” and paste your key; it saves itself.",
        "還沒有設定 AI 的 API Key。開啟設定（側邊欄豎條最下面的齒輪），在“AI 服務”一欄選一家服務，\
         填上 API Key，點別處就儲存。",
        "还没有设置 AI 的 API Key。打开设置（侧边栏竖条最下面的齿轮），在“AI 服务”一栏选一家服务，\
         填上 API Key，点别处就保存。",
    ))
}

fn no_model() -> AiError {
    AiError::Setup(t(
        "No AI model is set. Open the settings and enter one under “AI”, or pick one from the list of models.",
        "還沒有填 AI 的模型名。開啟設定，在“AI 服務”一欄的“模型”裡填上，或在模型列表裡點一個。",
        "还没有填 AI 的模型名。打开设置，在“AI 服务”一栏的“模型”里填上，或在模型列表里点一个。",
    ))
}

fn no_url() -> AiError {
    AiError::Setup(t(
        "The AI service has no address. Open the settings and enter it under “AI”.",
        "還沒有填 AI 的介面地址。開啟設定，在“AI 服務”一欄的“地址”裡填上。",
        "还没有填 AI 的接口地址。打开设置，在“AI 服务”一栏的“地址”里填上。",
    ))
}

fn api_error(code: u16, body: String) -> AiError {
    let hint = match code {
        401 => t(
            " (the API key is wrong or no longer valid)",
            "（API Key 不對或已失效）",
            "（API Key 不对或已失效）",
        ),
        403 => t(" (this key is not allowed to)", "（這個 key 沒有許可權）", "（这个 key 没有权限）"),
        404 => t(
            " (wrong address or model name)",
            "（介面地址或模型名不對）",
            "（接口地址或模型名不对）",
        ),
        429 => t(
            " (too many requests, or out of credit)",
            "（太頻繁或額度用完了）",
            "（太频繁或额度用完了）",
        ),
        _ => String::new(),
    };
    let text = format!("HTTP {code}{hint}: {}", error_text(&body));
    AiError::Api { code, body, text }
}

/// The error of a service in one line for a person: just the sentence of
/// {"error": {"message": ...}}, anything else squeezed and cut short
fn error_text(body: &str) -> String {
    let mut text = body.to_string();
    if let Ok(data) = serde_json::from_str::<Value>(body) {
        if let Some(obj) = data.as_object() {
            let err = obj.get("error");
            let mut msg = match err {
                Some(Value::Object(e)) => e.get("message").cloned(),
                Some(Value::String(s)) => Some(Value::String(s.clone())),
                _ => None,
            };
            if !msg.as_ref().map(truthy).unwrap_or(false) {
                msg = obj
                    .get("message")
                    .filter(|v| truthy(v))
                    .or_else(|| obj.get("detail"))
                    .cloned();
            }
            if let Some(Value::String(s)) = msg {
                if !s.trim().is_empty() {
                    text = s;
                }
            }
        }
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    cut(&text, 160, "…")
}

fn cut(s: &str, chars: usize, more: &str) -> String {
    if s.chars().count() > chars {
        format!("{}{more}", s.chars().take(chars).collect::<String>())
    } else {
        s.to_string()
    }
}

/// Like Python's truth of a JSON value
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// str() of a JSON value: strings as they are
fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn get_str(v: &Value, key: &str) -> String {
    v.get(key).map(text_of).unwrap_or_default()
}

// ---------------------------------------------------------------- settings

#[derive(Clone, Default)]
struct Cfg {
    base_url: String,
    model: String,
    analyze_model: String,
    api_key: String,
}

/// The names in ~/.wezterm-ai/.env of the settings
const ENV_KEYS: &[(&str, &str)] = &[
    ("api_key", "AI_API_KEY"),
    ("base_url", "AI_BASE_URL"),
    ("model", "AI_MODEL"),
    ("analyze_model", "AI_ANALYZE_MODEL"),
];

/// KEY=VALUE, without empty lines and # comments, quotes around the value removed
fn read_env_file(path: &Path) -> Option<HashMap<String, String>> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut vals = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
            vals.insert(k.trim().to_string(), v.to_string());
        }
    }
    Some(vals)
}

/// Spaces and a / at the end go; an address pasted with /chat/completions
/// is cut back to the base_url
fn norm_url(url: &str) -> String {
    let mut url = url.trim().trim_end_matches('/').to_string();
    for tail in ["/chat/completions", "/completions"] {
        if let Some(stripped) = url.strip_suffix(tail) {
            url = stripped.trim_end_matches('/').to_string();
        }
    }
    url
}

fn read_ai_config_json() -> Map<String, Value> {
    std::fs::read_to_string(ai_dir().join("config.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn env_file_path() -> PathBuf {
    match read_ai_config_json().get("env_file") {
        Some(v) if truthy(v) => PathBuf::from(text_of(v)),
        _ => ai_dir().join(".env"),
    }
}

/// What the user set before 261215, in ~/.wezterm-ai/.env and config.json
fn read_own_settings() -> Map<String, Value> {
    let cfg = read_ai_config_json();
    let mut own = Map::new();
    for (key, _) in ENV_KEYS {
        if let Some(v) = cfg.get(*key).filter(|v| truthy(v)) {
            own.insert(key.to_string(), Value::String(text_of(v)));
        }
    }
    if let Some(env) = read_env_file(&env_file_path()) {
        for (key, name) in ENV_KEYS {
            if let Some(v) = env.get(*name).filter(|v| !v.is_empty()) {
                own.insert(key.to_string(), Value::String(v.clone()));
            }
        }
    }
    own
}

/// The config file of WezTerm: what it runs has WEZTERM_CONFIG_FILE, and
/// without that (the built-in config) it is ~/.wezterm.lua
fn wezterm_config_file() -> PathBuf {
    match std::env::var_os("WEZTERM_CONFIG_FILE").map(PathBuf::from) {
        Some(path) if path.is_file() => path,
        _ => home().join(".wezterm.lua"),
    }
}

/// The name of the block, then those of the versions of 261215
const AI_BLOCK_NAMES: &[&str] = &["AI services", "AI 服務", "AI 服务"];
const LUA_STR: &str = r#"(?:'((?:[^'\\\r\n]|\\.)*)'|"((?:[^"\\\r\n]|\\.)*)")"#;

fn lua_unquote(caps: &regex::Captures, first: usize) -> String {
    let raw = caps
        .get(first)
        .or_else(|| caps.get(first + 1))
        .map(|m| m.as_str())
        .unwrap_or("");
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The block “AI services” of the config file: (the name of the one in
/// use, [each]); None without that block
fn read_lua_services() -> Option<(String, Vec<HashMap<String, String>>)> {
    let text = std::fs::read_to_string(wezterm_config_file()).ok()?;
    let mut range = None;
    for name in AI_BLOCK_NAMES {
        if let Some(start) = text.find(&format!("-- >>> {name}")) {
            if let Some(end) = text[start..].find(&format!("-- <<< {name}")) {
                range = Some((start, start + end));
                break;
            }
        }
    }
    let (start, end) = range?;
    let block = &text[start..end];
    let active_re = regex::Regex::new(&format!(r"\bai_service\s*=\s*{LUA_STR}")).unwrap();
    let active = active_re
        .captures(block)
        .map(|c| lua_unquote(&c, 1))
        .unwrap_or_default();
    let body = block.find("ai_services").map(|i| &block[i..]).unwrap_or("");
    let item_re = regex::Regex::new(r"\{([^{}]*)\}").unwrap();
    let field_re = regex::Regex::new(&format!(r"\b(\w+)\s*=\s*{LUA_STR}")).unwrap();
    let mut services = vec![];
    for item in item_re.captures_iter(body) {
        let mut fields = HashMap::new();
        for f in field_re.captures_iter(&item[1]) {
            fields.insert(f[1].to_string(), lua_unquote(&f, 2));
        }
        if fields.get("name").map(|n| !n.is_empty()).unwrap_or(false) {
            services.push(fields);
        }
    }
    Some((active, services))
}

fn check_complete(cfg: &Cfg) -> R<()> {
    if cfg.base_url.is_empty() {
        return Err(no_url());
    }
    if cfg.api_key.is_empty() {
        return Err(no_key());
    }
    if cfg.model.is_empty() {
        return Err(no_model());
    }
    Ok(())
}

/// What to use: the block “AI services” of the config file (261215 on),
/// or what used to be in ~/.wezterm-ai/.env when there is no such block
fn load_config(require_key: bool) -> R<Cfg> {
    let cfg = if let Some((active, services)) = read_lua_services() {
        let svc = services
            .iter()
            .find(|s| s.get("name") == Some(&active))
            .or_else(|| services.first());
        let svc = match svc {
            Some(svc) => svc.clone(),
            None if require_key => return Err(no_key()),
            None => HashMap::new(),
        };
        let field = |k: &str| svc.get(k).map(|v| v.trim().to_string()).unwrap_or_default();
        let model = field("model");
        let analyze = field("analyze_model");
        Cfg {
            base_url: norm_url(&field("base_url")),
            analyze_model: if analyze.is_empty() { model.clone() } else { analyze },
            model,
            api_key: field("api_key"),
        }
    } else {
        let own = read_own_settings();
        let field = |k: &str| own.get(k).map(text_of).unwrap_or_default();
        let model = field("model");
        let analyze = field("analyze_model");
        Cfg {
            base_url: norm_url(&field("base_url")),
            analyze_model: if analyze.is_empty() { model.clone() } else { analyze },
            model,
            api_key: field("api_key"),
        }
    };
    if require_key {
        check_complete(&cfg)?;
    }
    Ok(cfg)
}

/// The name of the service for a person, such as api.openai.com
fn service_name(cfg: &Cfg) -> String {
    match cfg.base_url.split_once("://") {
        Some((_, rest)) => rest.split('/').next().unwrap_or(rest).to_string(),
        None => cfg.base_url.clone(),
    }
}

/// The time zone and the time, for the AI to know what “today” is
fn local_time_text() -> String {
    let now = chrono::Local::now();
    let off = now.offset().local_minus_utc();
    let sign = if off >= 0 { '+' } else { '-' };
    let off = off.abs();
    format!(
        "UTC{sign}{:02}:{:02}，現在是 {}",
        off / 3600,
        off % 3600 / 60,
        now.format("%Y-%m-%d %H:%M")
    )
}

// ---------------------------------------------------------------- proxy

/// The proxy for a URL, the way Python's urllib finds it: the environment
/// (https_proxy, http_proxy, all_proxy, no_proxy) when it has one, otherwise
/// the system (Windows: Internet Settings; macOS: scutil --proxy)
fn proxy_for(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let hostport = rest.split('/').next().unwrap_or("");
    let hostport = hostport.rsplit('@').next().unwrap_or(hostport);
    let host = if let Some(h) = hostport.strip_prefix('[') {
        h.split(']').next().unwrap_or(h)
    } else {
        hostport.split(':').next().unwrap_or(hostport)
    }
    .to_ascii_lowercase();
    if host == "localhost" || host == "::1" || host.starts_with("127.") {
        return None;
    }

    let env = |name: &str| {
        std::env::var(name.to_ascii_lowercase())
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| std::env::var(name.to_ascii_uppercase()).ok().filter(|v| !v.is_empty()))
    };
    let env_proxy = env(&format!("{scheme}_proxy")).or_else(|| env("all_proxy"));
    let any_env = ["https_proxy", "http_proxy", "all_proxy"]
        .iter()
        .any(|n| env(n).is_some());
    if any_env {
        if let Some(no_proxy) = env("no_proxy") {
            for entry in no_proxy.split(',') {
                let entry = entry.trim().to_ascii_lowercase();
                if entry == "*" {
                    return None;
                }
                let entry = entry.trim_start_matches('.');
                let entry = entry.split(':').next().unwrap_or(entry);
                if !entry.is_empty() && (host == entry || host.ends_with(&format!(".{entry}"))) {
                    return None;
                }
            }
        }
        return env_proxy;
    }
    system_proxy(&scheme, &host)
}

/// * as any run of characters, the rest compared without case
fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let t: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(windows)]
fn system_proxy(scheme: &str, host: &str) -> Option<String> {
    use winreg::enums::HKEY_CURRENT_USER;
    let key = winreg::RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    let enabled: u32 = key.get_value("ProxyEnable").unwrap_or(0);
    if enabled == 0 {
        return None;
    }
    let server: String = key.get_value("ProxyServer").ok()?;
    let over: String = key.get_value("ProxyOverride").unwrap_or_default();
    for entry in over.split(';') {
        let entry = entry.trim();
        if entry.eq_ignore_ascii_case("<local>") {
            if !host.contains('.') {
                return None;
            }
        } else if !entry.is_empty() && glob_match(entry, host) {
            return None;
        }
    }
    let server = server.trim();
    let addr = if server.contains('=') || server.contains(';') {
        let mut by_scheme = HashMap::new();
        for part in server.split(';') {
            if let Some((proto, addr)) = part.split_once('=') {
                by_scheme.insert(proto.trim().to_ascii_lowercase(), addr.trim().to_string());
            }
        }
        by_scheme
            .get(scheme)
            .or_else(|| by_scheme.get("http"))
            .cloned()?
    } else {
        server.to_string()
    };
    if addr.is_empty() {
        None
    } else if addr.contains("://") {
        Some(addr)
    } else {
        Some(format!("http://{addr}"))
    }
}

#[cfg(target_os = "macos")]
fn system_proxy(scheme: &str, host: &str) -> Option<String> {
    let out = std::process::Command::new("/usr/sbin/scutil")
        .arg("--proxy")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut vals = HashMap::new();
    let mut exceptions = vec![];
    let mut in_exceptions = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("ExceptionsList") {
            in_exceptions = true;
            continue;
        }
        if in_exceptions {
            if line == "}" {
                in_exceptions = false;
            } else if let Some((_, v)) = line.split_once(" : ") {
                exceptions.push(v.trim().to_string());
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(" : ") {
            vals.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    if vals.get("ExcludeSimpleHostnames").map(|v| v == "1").unwrap_or(false)
        && !host.contains('.')
    {
        return None;
    }
    if exceptions.iter().any(|e| glob_match(e, host)) {
        return None;
    }
    let prefix = if scheme == "https" { "HTTPS" } else { "HTTP" };
    if vals.get(&format!("{prefix}Enable")).map(|v| v == "1").unwrap_or(false) {
        let proxy = vals.get(&format!("{prefix}Proxy"))?;
        let port = vals
            .get(&format!("{prefix}Port"))
            .cloned()
            .unwrap_or_else(|| "80".into());
        return Some(format!("http://{proxy}:{port}"));
    }
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_proxy(_scheme: &str, _host: &str) -> Option<String> {
    None
}

// ---------------------------------------------------------------- the API

/// TLS is rustls with the root certificates of Mozilla built into the
/// program (webpki-roots): nothing of the system is needed
fn agent(url: &str, timeout: Duration) -> R<ureq::Agent> {
    Ok(http_builder(url)
        .timeout_connect(Duration::from_secs(15).min(timeout))
        .timeout(timeout)
        .build())
}

/// HTTP for a URL, through the proxy for it if any; also for the updates
/// (update.rs)
pub(crate) fn http_builder(url: &str) -> ureq::AgentBuilder {
    let mut builder = ureq::AgentBuilder::new();
    if let Some(proxy) = proxy_for(url) {
        match ureq::Proxy::new(&proxy) {
            Ok(proxy) => builder = builder.proxy(proxy),
            Err(err) => log::warn!("proxy {proxy}: {err}"),
        }
    }
    builder
}

/// GET (body None) or POST JSON to base_url + path; the JSON of the answer
fn api_request(cfg: &Cfg, path: &str, body: Option<&Value>, timeout: Duration) -> R<Value> {
    let url = format!("{}{path}", cfg.base_url.trim_end_matches('/'));
    let agent = agent(&url, timeout)?;
    let auth = format!("Bearer {}", cfg.api_key);
    let result = match body {
        Some(body) => agent
            .post(&url)
            .set("Authorization", &auth)
            .set("Content-Type", "application/json")
            .send_string(&body.to_string()),
        None => agent.get(&url).set("Authorization", &auth).call(),
    };
    let response = match result {
        Ok(response) => response,
        Err(ureq::Error::Status(code, response)) => {
            let body = response.into_string().unwrap_or_default();
            return Err(api_error(code, body.chars().take(2000).collect()));
        }
        Err(ureq::Error::Transport(err)) => {
            let mut reason = err.kind().to_string();
            if let Some(message) = err.message() {
                reason = format!("{reason}: {message}");
            }
            if let Some(source) = std::error::Error::source(&err) {
                reason = format!("{reason}: {source}");
            }
            return other(format!(
                "{}{reason} ({})",
                t("Network error: ", "網路錯誤：", "网络错误："),
                cfg.base_url
            ));
        }
    };
    let text = response.into_string().map_err(|e| {
        AiError::Other(format!(
            "{}{e} ({})",
            t("Network error: ", "網路錯誤：", "网络错误："),
            cfg.base_url
        ))
    })?;
    serde_json::from_str(&text).map_err(|_| {
        AiError::Other(format!(
            "{}{path}{}",
            cfg.base_url,
            t(
                " did not return JSON. Is the address right? It should end with /v1",
                " 返回的不是 JSON，介面地址可能填錯了（要填到 /v1 這一級）",
                " 返回的不是 JSON，接口地址可能填错了（要填到 /v1 这一级）"
            )
        ))
    })
}

/// POST /chat/completions. Services differ in the optional parameters they
/// take: when one is refused with 400, try again without it or with another
fn post_chat(cfg: &Cfg, body: &Map<String, Value>, timeout: Duration) -> R<Value> {
    let mut body = body.clone();
    for _ in 0..4 {
        match api_request(cfg, "/chat/completions", Some(&Value::Object(body.clone())), timeout) {
            Err(AiError::Api { code, body: text, .. }) if code == 400 || code == 422 => {
                let low = text.to_lowercase();
                if body.contains_key("max_tokens") && low.contains("max_completion_tokens") {
                    // The reasoning models of OpenAI
                    let v = body.remove("max_tokens").unwrap();
                    body.insert("max_completion_tokens".into(), v);
                } else if body.contains_key("reasoning_effort") && low.contains("reasoning") {
                    // Not a reasoning model
                    body.remove("reasoning_effort");
                } else if body.contains_key("response_format")
                    && (low.contains("response_format") || low.contains("json"))
                {
                    // No JSON mode: the prompt asks for JSON anyway
                    body.remove("response_format");
                } else {
                    return Err(api_error(code, text));
                }
            }
            result => return result,
        }
    }
    other(t(
        "The service keeps refusing the parameters of the request",
        "介面一直拒絕這次請求的引數",
        "接口一直拒绝这次请求的参数",
    ))
}

/// The JSON of the model: some wrap it in ```json or add a few words around
/// it, so take the object in the middle
fn parse_reply(content: &str) -> Result<Value, String> {
    if let Ok(v) = serde_json::from_str(content) {
        return Ok(v);
    }
    let re = regex::Regex::new(r"(?s)\{.*\}").unwrap();
    match re.find(content) {
        Some(m) => serde_json::from_str(m.as_str()).map_err(|e| e.to_string()),
        None => Err(t("no JSON object found", "找不到 JSON 物件", "找不到 JSON 对象")),
    }
}

/// history: the conversation so far, between system and this user message
fn chat(
    cfg: &Cfg,
    model: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
    effort: &str,
    timeout: Duration,
    history: &[Value],
) -> R<Value> {
    let mut messages = vec![json!({"role": "system", "content": system})];
    messages.extend(history.iter().cloned());
    messages.push(json!({"role": "user", "content": user}));
    let mut body = Map::new();
    body.insert("model".into(), json!(model));
    body.insert("messages".into(), Value::Array(messages));
    body.insert("response_format".into(), json!({"type": "json_object"}));
    body.insert("max_tokens".into(), json!(max_tokens));
    body.insert("reasoning_effort".into(), json!(effort));
    // Now and then a model answers with nothing or broken JSON (261106: about
    // one in four for one question; 261217: DeepSeek's JSON mode, now and
    // then only blanks), so ask again, up to three times in all
    let mut err = String::new();
    for attempt in 1..=3 {
        let data = post_chat(cfg, &body, timeout)?;
        let choice = data.get("choices").and_then(|c| c.get(0));
        let message = choice.and_then(|c| c.get("message"));
        let (choice, message) = match (choice, message) {
            (Some(c), Some(m)) if m.is_object() => (c, m),
            _ => {
                return other(format!(
                    "{}{}",
                    t(
                        "Unexpected answer, not in the OpenAI format? ",
                        "介面返回的格式不對（不是 OpenAI 格式？）：",
                        "接口返回的格式不对（不是 OpenAI 格式？）："
                    ),
                    cut(&data.to_string(), 200, "")
                ))
            }
        };
        let content = message.get("content").map(text_of).unwrap_or_default();
        match parse_reply(&content) {
            Ok(v) => return Ok(v),
            Err(e) => {
                err = format!(
                    "{} (finish_reason={}, {}): {e}",
                    t(
                        "The AI did not return valid JSON",
                        "AI 返回的不是有效 JSON",
                        "AI 返回的不是有效 JSON"
                    ),
                    choice.get("finish_reason").map(text_of).unwrap_or_else(|| "None".into()),
                    content.chars().count()
                );
                eprintln!("#{attempt}: {err}\n{}", cut(&content, 300, "…"));
            }
        }
    }
    other(err)
}

// ---------------------------------------------------------------- ask

const ASK_SYSTEM: &str = r##"你是終端命令助手。使用者用自然語言描述想做的事，你給出可以直接貼上到當前終端執行的命令。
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
- 只輸出 JSON：{"commands":[{"cmd":"...","desc":"...","danger":false}]}"##;

/// Added when the foreground of the pane is a TUI program: the answer has
/// to be something to type into that program
const ASK_TUI_RULES: &str = r##"
【當前在 TUI 程式裡提問】使用者按快捷鍵時，窗格前臺執行的是 {label}，不是 shell 提示符。你給的 cmd 會被填進這個程式的輸入框（不會自動回車），所以：
- 先判斷使用者要的是“這個程式自己的操作”（切模型、壓縮上下文、恢復會話、許可權、設定、退出等），還是“在這個程式裡跑一條 shell 命令”（查檔案、git、埠、程序等）。
- 程式自己的操作：給它的斜槓命令或輸入寫法，例如 /model。
- shell 命令：{shell_rule}
- 只能靠快捷鍵完成的操作（如 Shift+Tab、Esc、Ctrl+O）：cmd 寫成以 # 開頭的說明，例如 "# 快捷鍵：Shift+Tab 切換許可權模式"；這類條目不會被髮送，只提示使用者。
- 不確定程式是否支援某條斜槓命令時，參考【螢幕最近輸出】裡的提示（很多程式會顯示 "/ commands"、"! bash" 之類），寧可給 /help 也不要編造。
{guide}"##;

fn tui_guide(id: &str) -> &'static str {
    match id {
        "claude" => "Claude Code（Anthropic 的命令列程式設計助手）：
- 常用斜槓命令：/help /clear /compact [保留重點] /model /config /resume /context /cost /usage /status /init /memory /mcp /agents /hooks /permissions /add-dir /review /export /rewind /doctor /login /logout /exit；以輸入 / 後彈出的列表為準。
- 以 ! 開頭直接執行 shell 命令（本機是 Git Bash，規則同上面的本機 bash 環境）；@檔案路徑 引用檔案。
- 快捷鍵：Shift+Tab 切換許可權模式（預設/自動接受/計劃…），Esc 中斷，連按兩次 Esc 回退到之前的訊息，Ctrl+O 檢視詳細記錄，Ctrl+C 兩次退出。
- 使用者也可以直接用自然語言讓 Claude 做事；適合時可以給一條寫好的提示詞作為 cmd（不以 / 或 ! 開頭）。",
        "codex" => "OpenAI Codex CLI：
- 常用斜槓命令：/model /approvals /new /resume /init /compact /diff /mention /status /review /mcp /quit；以輸入 / 後彈出的列表為準。
- 以 ! 開頭執行本地 shell 命令（Windows 上由 Codex 選擇的 shell 執行，優先給跨 shell 通用的命令，如 git、Windows 自帶命令）。
- 也可以直接用自然語言下達任務，適合時給一條寫好的提示詞作為 cmd。",
        "pi" => "pi（pi-coding-agent 命令列程式設計助手）：
- 螢幕底部提示“/ commands · ! bash”：/ 開頭是程式命令，! 開頭執行 bash 命令（本機 Git Bash）。
- 常見命令如 /model /settings /resume /new /compact /export /hotkeys，以輸入 / 後的列表為準；Esc 中斷，Ctrl+C 清空、Ctrl+D 退出，Ctrl+O 顯示完整幫助。
- 也可以直接用自然語言下達任務。",
        "gemini" => "Gemini CLI：/ 開頭是程式命令（/help /chat /memory /tools /mcp /stats /quit 等），! 開頭執行 shell 命令，@ 引用檔案。",
        "opencode" => "opencode：/ 開頭是程式命令（/help /models /sessions /new /compact /share 等），! 開頭執行 shell 命令。",
        "vim" => "Vim/Neovim：cmd 寫成在普通模式下要輸入的內容，Ex 命令以 : 開頭（如 :%s/舊/新/g、:w、:set number），搜尋以 / 開頭。
如果使用者當前可能在插入模式，在 desc 裡提醒先按 Esc。不要給 shell 命令；確實需要時用 :!命令 的寫法。",
        "python" => "Python 互動式直譯器（REPL）：cmd 寫成 Python 程式碼（單行；多步用 ; 連線），不要給 shell 命令；確實需要時用 import subprocess 或 os.system。
用 subprocess 讀 Windows 指令（ping、ipconfig、tasklist、wevtutil 等）的輸出時指定系統本地編碼（如 encoding='mbcs'），不要直接用 text=True：本機設了 PYTHONUTF8=1，text=True 會按 UTF-8 解碼成亂碼。",
        "node" => "Node.js REPL：cmd 寫成 JavaScript 程式碼（單行），REPL 命令以 . 開頭（.help .exit .load）。",
        "sql" => "資料庫命令列客戶端：根據程序名和螢幕判斷是 MySQL/MariaDB、PostgreSQL（psql）、SQLite、DuckDB、Redis 還是 MongoDB，
給對應的 SQL 或客戶端命令（psql 的 \\dt \\d 表名、sqlite3 的 .tables .schema、MySQL 的 SHOW TABLES; 等），SQL 語句以 ; 結尾。修改/刪除資料的語句 danger 為 true。",
        "pager" => "less/man 分頁器：只能按鍵操作。cmd 用 /關鍵詞 表示搜尋；翻頁、跳轉、退出等用以 # 開頭的快捷鍵說明（如 \"# 快捷鍵：q 退出，G 跳到末尾\"）。",
        "monitor" => "系統監視器（htop/btop/top）：基本靠按鍵操作，用以 # 開頭的快捷鍵說明（如 \"# 快捷鍵：F6 選擇排序列，F9 結束程序\"）；需要查詢時可在 desc 裡建議退出後用 shell 命令。",
        "lazygit" => "Git TUI（lazygit/gitui/tig）：主要靠按鍵操作，用以 # 開頭的快捷鍵說明；需要 git 命令時在 desc 裡說明要退出或在其他窗格執行。",
        "filemgr" => "終端檔案管理器（yazi/ranger/lf/nnn/mc）：主要靠按鍵操作，用以 # 開頭的快捷鍵說明；ranger/lf 可用 : 開頭的命令，yazi 用 : 或 ; 執行 shell 命令。",
        "tmux" => "tmux/zellij：前臺是終端複用器，裡面通常還是 shell。shell 命令照常給；tmux 自身操作用 # 開頭的快捷鍵說明（字首鍵預設 Ctrl+B）。",
        _ => "",
    }
}

/// TUIs whose ! commands run in the local Git Bash, so they can be checked
const TUI_BASH_PREFIX: &[&str] = &["claude", "pi"];

fn describe_tui(ctx: &Value) -> String {
    let tui = match ctx.get("tui") {
        Some(tui) if truthy(tui) => tui,
        _ => return String::new(),
    };
    let id = get_str(tui, "id");
    let mut label = get_str(tui, "label");
    if label.is_empty() {
        label = if id.is_empty() { "未知程式".into() } else { id.clone() };
    }
    let prefix = get_str(tui, "shell_prefix");
    let shell_rule = if !prefix.is_empty() {
        format!(
            "以 {prefix} 開頭，例如 \"{prefix} git status\"；命令本身要符合上面【環境資訊】裡的系統和 shell。"
        )
    } else if id == "other" {
        format!(
            "這個程式（{label}）不一定接受 shell 命令；如果使用者要的是 shell 命令，照常給出，\
             並在 desc 裡提醒“需要先退出當前程式或在另一個窗格執行”。"
        )
    } else {
        "這個程式裡一般不能直接執行 shell 命令，按下面的說明給出它自己的寫法。".to_string()
    };
    let guide = if id == "other" {
        let argv = tui.get("argv").filter(|v| truthy(v)).map(text_of);
        format!(
            "前臺程式是 {label}{}。結合螢幕內容判斷它接受什麼輸入。",
            argv.map(|a| format!("，命令列：{}", redact_line(&a)))
                .unwrap_or_default()
        )
    } else {
        tui_guide(&id).to_string()
    };
    let mut text = ASK_TUI_RULES
        .replace("{label}", &label)
        .replace("{shell_rule}", &shell_rule)
        .replace("{guide}", &guide);
    let chain = get_str(tui, "chain");
    if !chain.is_empty() {
        text.push_str(&format!("\n- 程序鏈：{chain}"));
    }
    text
}

/// Lines to leave out of what goes to the AI: they may have keys, tokens, passwords
fn secret_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"(?i)(api[_-]?key|token|secret|passw|passwd|bearer|authorization|cookie|private[_-]?key|sk-[a-z0-9]{16,}|ghp_[a-z0-9]{20,}|github_pat_|xox[bp]-|AKIA[0-9A-Z]{12,}|^\s*export\s+\w+=|--password|\b(mysql|mysqldump|sshpass|psql)\b.*\s-p)",
        )
        .unwrap()
    })
}

fn ipv4_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}\b").unwrap())
}

fn redact_line(s: &str) -> String {
    let s = ipv4_re().replace_all(s, "<IP>").to_string();
    if secret_re().is_match(&s) {
        "<已省略>".into()
    } else {
        s
    }
}

const LOCAL_TOOLS: &[&str] = &[
    "docker", "wsl", "winget", "scoop", "choco", "git", "gh", "python", "uv", "node", "npm", "pnpm",
    "deno", "cargo", "rustup", "go", "java", "mvn", "cmake", "rg", "fd", "jq", "fzf", "7z", "ffmpeg",
    "kubectl", "ssh", "curl", "claude", "code", "ollama",
];
const PROJECT_MARKERS: &[(&str, &str)] = &[
    ("Cargo.toml", "Rust/Cargo"),
    ("package.json", "Node.js"),
    ("pnpm-lock.yaml", "pnpm"),
    ("pyproject.toml", "Python"),
    ("requirements.txt", "Python(pip)"),
    ("uv.lock", "uv"),
    ("go.mod", "Go"),
    ("pom.xml", "Maven"),
    ("build.gradle", "Gradle"),
    ("CMakeLists.txt", "CMake"),
    ("Makefile", "Make"),
    ("Dockerfile", "Docker"),
    ("docker-compose.yml", "Docker Compose"),
    ("compose.yaml", "Docker Compose"),
    ("flake.nix", "Nix"),
];

/// Common Linux commands, each looked for in the local bash (Git for Windows
/// comes with a small part of MSYS2)
const LINUX_COMMANDS: &[&str] = &[
    "ls", "cat", "grep", "sed", "awk", "find", "xargs", "sort", "uniq", "wc", "head", "tail", "cut", "tr", "diff",
    "du", "df", "stat", "file", "tree", "less", "vim", "nano", "tar", "gzip", "xz", "zstd", "unzip", "zip", "7z",
    "curl", "wget", "ssh", "scp", "rsync", "ping", "nslookup", "dig", "traceroute", "nc", "netstat", "ss", "ip",
    "ifconfig", "ps", "top", "htop", "free", "uptime", "kill", "pkill", "pgrep", "killall", "lsof", "watch",
    "tmux", "jq", "base64", "sha256sum", "md5sum", "xxd", "bc", "make", "sudo", "systemctl", "journalctl",
    "crontab", "uname", "whoami", "hostname", "date", "tee", "realpath", "cygpath", "iconv", "perl",
];
/// Builtins and keywords of bash: there without being on PATH
const SHELL_BUILTINS: &[&str] = &[
    "cd", "echo", "printf", "export", "source", ".", "alias", "type", "which", "test", "[", "[[",
    "read", "kill", "time", "exec", "eval", "true", "false", "history", "fc", "jobs", "fg", "bg", "pwd", "set",
    "unset", "local", "for", "while", "until", "if", "then", "else", "elif", "fi", "do", "done", "case", "esac",
    "function", "return", "exit", "wait", "ulimit", "umask", "command", "builtin", "shopt", "bind", "complete",
    "pushd", "popd", "dirs", "let", "declare", "typeset", "trap", "shift", "break", "continue", "{", "}", "(", ")",
];
/// Found, but not usable
const FAKE_COMMANDS: &[&str] = &[
    "sudo",    // Windows 11 has sudo.exe, but it is off until turned on in the settings
    "python3", // The stub of the Microsoft Store (WindowsApps\python3.exe): no output, exit code 49
];

/// Where Git for Windows is: Program Files, or in the user's folder
fn git_root() -> PathBuf {
    let program_files =
        std::env::var_os("ProgramFiles").unwrap_or_else(|| OsString::from(r"C:\Program Files"));
    let local = std::env::var_os("LOCALAPPDATA").unwrap_or_default();
    for root in [
        PathBuf::from(&program_files).join("Git"),
        PathBuf::from(&local).join("Programs").join("Git"),
    ] {
        if root.join("bin").join("bash.exe").is_file() {
            return root;
        }
    }
    PathBuf::from(r"C:\Program Files\Git")
}

const LOCAL_BASH_RULES: &[&str] = &[
    "- 本機 bash 的寫法，按優先順序選：",
    "  1. 先用 bash 和 GNU 工具。MSYS2 有 /proc：記憶體 grep -E \"^(Mem|Swap)\" /proc/meminfo（沒有 MemAvailable 這一項），開機時長 uptime，CPU 核數 nproc，CPU 型號 grep -m1 \"model name\" /proc/cpuinfo，程序列表 ps -W（包括 Windows 程序，但只有 PID 和路徑，沒有 CPU、記憶體佔用；要按佔用排序用 tasklist 或 pwsh）",
    "  2. 再用 Windows 內建指令：tasklist、taskkill、netstat -ano、ipconfig、systeminfo。它們的中文輸出使用系統內碼表，接 grep、sort 等管線時注意編碼轉換；wevtutil 的文字輸出裡夾著空位元組（NUL），接 grep 時要寫 grep -a，否則只顯示 Binary file (standard input) matches；wmic 已經被 Windows 移除，不要用",
    "  3. 只有 Windows 專屬、沒有 POSIX 做法的操作（登錄檔、服務、計劃任務、WMI/CIM、網絡卡設定、事件日誌、ACL 等），才寫 pwsh -NoProfile -Command '...'。外層必須用單引號：放在雙引號裡，$_、$x 會先被 bash 展開；PowerShell 裡面的字串改用雙引號，如 @{n=\"MB\";e={$_.WS/1MB}}。用 pwsh（PowerShell 7），不用 powershell。pwsh 的輸出接管線時同樣走系統內碼表，需注意編碼轉換",
];
const PATHCONV_ON_RULES: &[&str] = &[
    "- 設定了 MSYS_NO_PATHCONV=1：Windows 命令的開關一律單斜槓（taskkill /F /PID 123、tasklist /fi \"imagename eq x.exe\"），寫 //F 會報“無效語法”",
    "- 路徑：MSYS 工具（ls、grep、sed、find、tar、ssh、scp）認 /c/Users/... 和 C:/Users/...；原生 Windows 程式（python、node、git、curl、cargo、docker 等 .exe）只寫 C:/Users/...，/c/xx、/tmp、/dev/null 會原樣傳過去，被當成當前磁碟機代號下的路徑；作為引數傳給它們的空裝置寫 NUL（如 curl -o NUL）。bash 自己的重定向不受影響，照常寫 >/dev/null、2>&1，不要寫 >NUL",
];
const PATHCONV_OFF_RULES: &[&str] = &[
    "- 沒有設定 MSYS_NO_PATHCONV：Git Bash 會把以 / 開頭的引數當成路徑改寫，所以傳給 Windows 命令的開關要寫雙斜槓（taskkill //F //PID 123、tasklist //fi \"imagename eq x.exe\"），單斜槓會被改成 C:/Program Files/Git/F 這樣的路徑",
    "- 路徑：MSYS 工具（ls、grep、sed、find、tar、ssh、scp）認 /c/Users/... 和 C:/Users/...；原生 Windows 程式（python、node、git、curl 等 .exe）收到的 /c/xx、/tmp 引數會被自動轉成 Windows 路徑，但寫在 --opt=/c/xx 或引號拼接裡的不一定轉，給它們路徑時優先寫 C:/Users/...。bash 自己的重定向照常寫 >/dev/null、2>&1",
];
const COMMON_BASH_RULES: &[&str] = &[
    "- 傳給原生 Windows 程式的引數裡不要寫中文：curl -w 的標籤、PowerShell 的列名和輸出文字一律用英文。中文引數會按系統內碼表傳進去，輸出接到管道時變成亂碼",
    "- 不要用 chcp 65001 或 PowerShell 的 [Console]::OutputEncoding 把輸出改成 UTF-8：ping、wevtutil 會變成英文或仍輸出舊編碼，而且改動會留給之後的命令，那時再接 iconv 反而變成亂碼",
];
const JP_RULE: &str = "- 服務因為所在地區拒絕訪問時（HTTP 451、restricted location、not available in your region，如幣安），在命令前加 jp 走日本節點，如 jp curl ...；jp 只對 curl、python、node、git 這類讀代理環境變數的程式有效";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A bash builtin, or an alias or function of ~/.bashrc
    Shell,
    /// MSYS2 tools and bash scripts in ~/bin (open, jp): take /c/xx paths
    Msys,
    /// A Windows program: /dev/null and /tmp reach it as they are
    Native,
}

/// Looks up the programs of the local Git Bash, in the order of PATH of a
/// pane (~/.bashrc puts ucrt64 or mingw64, usr/bin and ~/bin first)
struct Commands {
    dirs: Vec<(PathBuf, Kind)>,
    bashrc: OnceLock<BTreeSet<String>>,
    cache: Mutex<HashMap<String, Option<Kind>>>,
}

impl Commands {
    fn new() -> Self {
        let root = git_root();
        let mut dirs = vec![
            (root.join("ucrt64").join("bin"), Kind::Native),
            (root.join("mingw64").join("bin"), Kind::Native),
            (root.join("usr").join("bin"), Kind::Msys),
            (home().join("bin"), Kind::Msys),
        ];
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path).filter(|d| !d.as_os_str().is_empty()).map(|d| (d, Kind::Native)));
        }
        Self {
            dirs,
            bashrc: OnceLock::new(),
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// The aliases and functions of ~/.bashrc (ll, la and the like)
    fn bashrc_names(&self) -> &BTreeSet<String> {
        self.bashrc.get_or_init(|| {
            let text = std::fs::read(home().join(".bashrc"))
                .map(|b| String::from_utf8_lossy(&b).to_string())
                .unwrap_or_default();
            let mut names = BTreeSet::new();
            let alias = regex::Regex::new(r"(?m)^\s*alias\s+([\w.-]+)=").unwrap();
            let func = regex::Regex::new(r"(?m)^\s*(?:function\s+)?([A-Za-z_][\w-]*)\s*\(\)\s*\{").unwrap();
            for c in alias.captures_iter(&text).chain(func.captures_iter(&text)) {
                names.insert(c[1].to_string());
            }
            names
        })
    }

    fn kind(&self, name: &str) -> Option<Kind> {
        if let Some(kind) = self.cache.lock().unwrap().get(name) {
            return *kind;
        }
        let kind = self.look_up(name);
        self.cache.lock().unwrap().insert(name.to_string(), kind);
        kind
    }

    fn look_up(&self, name: &str) -> Option<Kind> {
        if FAKE_COMMANDS.contains(&name) {
            return None;
        }
        if SHELL_BUILTINS.contains(&name) {
            return Some(Kind::Shell);
        }
        for (dir, kind) in &self.dirs {
            let base = dir.join(name);
            if dir.join(format!("{name}.exe")).is_file() {
                return Some(*kind);
            }
            // bash adds .exe by itself, but not the rest of PATHEXT (.com,
            // .bat, .cmd, such as tree.com of Windows); a file without an
            // extension is a shell script that bash runs itself
            if base.is_file() {
                return Some(Kind::Msys);
            }
        }
        // Only in ~/.bashrc (aliases such as ll); ls or grep made aliases
        // were found as files above
        if self.bashrc_names().contains(name) {
            Some(Kind::Shell)
        } else {
            None
        }
    }

    fn exists(&self, name: &str) -> bool {
        self.kind(name).is_some()
    }
}

fn commands() -> &'static Commands {
    static COMMANDS: OnceLock<Commands> = OnceLock::new();
    COMMANDS.get_or_init(Commands::new)
}

/// How to write for the local Git Bash, as this computer has it: whether
/// there is pwsh, open or scripts such as jp, and whether the pane has
/// MSYS_NO_PATHCONV (reported by the Lua config; taken as set when not)
fn local_bash_rules(ctx: &Value) -> Vec<String> {
    let mut rules: Vec<String> = LOCAL_BASH_RULES.iter().map(|s| s.to_string()).collect();
    if !commands().exists("pwsh") {
        rules = rules
            .into_iter()
            .map(|r| {
                r.replace(
                    "用 pwsh（PowerShell 7），不用 powershell。",
                    "這臺電腦沒有 pwsh（PowerShell 7），用 powershell。",
                )
                .replace("pwsh -NoProfile", "powershell -NoProfile")
                .replace("pwsh 的輸出", "powershell 的輸出")
            })
            .collect();
    }
    let pathconv = ctx.get("msys_no_pathconv").map(truthy).unwrap_or(true);
    let extra = if pathconv { PATHCONV_ON_RULES } else { PATHCONV_OFF_RULES };
    rules.extend(extra.iter().map(|s| s.to_string()));
    rules.extend(COMMON_BASH_RULES.iter().map(|s| s.to_string()));
    let py = "Python 用 python，不要用 python3（Windows 上常是微軟商店的空殼）";
    let opener = if commands().exists("open") {
        "開啟檔案、資料夾或網址用 open <路徑或網址>，不要用 start、explorer、Start-Process".to_string()
    } else {
        let slash = if pathconv { "/" } else { "//" };
        format!(
            "開啟當前資料夾用 explorer .；開啟別的檔案、資料夾或網址用 cmd {slash}c start \"\" \"<路徑或網址>\"（路徑先用 cygpath -w 轉成 Windows 寫法）"
        )
    };
    rules.push(format!("- {py}；{opener}"));
    if commands().exists("jp") {
        rules.push(JP_RULE.to_string());
    }
    rules
}

/// pwsh -Command "...": bash expands the $_ and $x in it first, and a \" at
/// the end escapes the quote, so only single quotes will do
fn pwsh_quote_problem(cmd: &str) -> bool {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r#"(?i)(?:^|[\s(])(?:pwsh|powershell)(?:\.exe)?\s(?:[^"']*?\s)?-(?:c|command)\s+""#)
            .unwrap()
    })
    .is_match(cmd)
}

/// Splits at | && || ; & and $(, but not within quotes (such as pwsh
/// -Command '... | Select-Object'), nor at the & of 2>&1 and &>file. With
/// keep_sep, the separators are elements of their own (commands at even
/// indices), and joining them gives back the command.
fn split_segments(cmd: &str, keep_sep: bool) -> Vec<String> {
    let c: Vec<char> = cmd.chars().collect();
    let starts = |i: usize, s: &str| {
        let s: Vec<char> = s.chars().collect();
        c.len() >= i + s.len() && c[i..i + s.len()] == s[..]
    };
    let mut segs = vec![];
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if let Some(q) = quote {
            if ch == '\\' && q == '"' && i + 1 < c.len() {
                cur.push(ch);
                cur.push(c[i + 1]);
                i += 2;
                continue;
            }
            if ch == q {
                quote = None;
            }
            cur.push(ch);
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
            cur.push(ch);
        } else if ch == '&' && ((i > 0 && (c[i - 1] == '<' || c[i - 1] == '>')) || starts(i, "&>")) {
            cur.push(ch);
        } else if "|;&\n".contains(ch) || starts(i, "$(") {
            segs.push(std::mem::take(&mut cur));
            let n = if starts(i, "||") || starts(i, "&&") || starts(i, "$(") { 2 } else { 1 };
            if keep_sep {
                segs.push(c[i..i + n].iter().collect());
            }
            i += n;
            continue;
        } else {
            cur.push(ch);
        }
        i += 1;
    }
    segs.push(cur);
    segs
}

/// What runs in front of a program (jp has this one command use a node in Japan)
const CMD_WRAPPERS: &[&str] = &["time", "command", "nohup", "exec", "jp"];

/// The program a segment runs, past VAR=value and wrappers such as time and
/// jp; None for variables, paths and placeholders
fn segment_program(seg: &str) -> Option<String> {
    static ASSIGN: OnceLock<regex::Regex> = OnceLock::new();
    let assign = ASSIGN.get_or_init(|| regex::Regex::new(r"^\w+=").unwrap());
    let seg = seg.trim().trim_start_matches(|c| c == '(' || c == '{');
    let mut tokens = seg.split_whitespace().peekable();
    while let Some(tok) = tokens.peek() {
        if assign.is_match(tok) || CMD_WRAPPERS.contains(tok) {
            tokens.next();
        } else {
            break;
        }
    }
    let name = tokens.next()?.trim_matches(|c| c == '\'' || c == '"');
    if name.is_empty()
        || name.starts_with(['<', '$', '-', '#'])
        || name.contains('/')
        || name.contains('\\')
    {
        return None;
    }
    Some(name.to_string())
}

/// The programs of each segment (pipes, &&, ;, $( )) that this computer doesn't have
fn missing_commands(cmd: &str) -> Vec<String> {
    let mut missing: Vec<String> = vec![];
    for seg in split_segments(cmd, false) {
        if let Some(name) = segment_program(&seg) {
            if !commands().exists(&name) && !missing.contains(&name) {
                missing.push(name);
            }
        }
    }
    missing
}

/// /dev/null as an argument of a Windows program (curl, python, git…) is NUL:
/// with MSYS_NO_PATHCONV=1 it reaches them as it is, and curl -o /dev/null
/// fails with (23). Redirections of bash and arguments of MSYS tools stay.
fn fix_native_args(cmd: &str) -> String {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        fancy_regex::Regex::new(r"(^|[^\s>])(\s+)/dev/null(?=$|[\s;|&)])").unwrap()
    });
    let mut pieces = split_segments(cmd, true);
    for i in (0..pieces.len()).step_by(2) {
        if let Some(name) = segment_program(&pieces[i]) {
            if commands().kind(&name) == Some(Kind::Native) {
                pieces[i] = re
                    .replace_all(&pieces[i], |caps: &fancy_regex::Captures| {
                        format!("{}{}NUL", &caps[1], &caps[2])
                    })
                    .to_string();
            }
        }
    }
    pieces.concat()
}

/// The screen before it goes out: lines that may have keys are left out,
/// IP addresses become <IP>
fn redact(text: &str) -> Vec<String> {
    let mut out = vec![];
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        if secret_re().is_match(line) {
            out.push("<該行可能含金鑰，已省略>".to_string());
            continue;
        }
        out.push(ipv4_re().replace_all(line, "<IP>").chars().take(200).collect());
    }
    out
}

/// The cwd of OSC 7 can be /C:/xx, C:/xx or /c/xx: a Windows path
fn win_path(cwd: &str) -> String {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"^/?([A-Za-z]):?(/.*)?$").unwrap());
    match re.captures(cwd) {
        Some(c) => format!(
            "{}:{}",
            c[1].to_uppercase(),
            c.get(2).map(|m| m.as_str()).unwrap_or("/")
        ),
        None => cwd.to_string(),
    }
}

fn git_branch(path: &Path) -> Option<String> {
    let mut p = path.to_path_buf();
    loop {
        let head = p.join(".git").join("HEAD");
        if head.is_file() {
            let bytes = std::fs::read(&head).ok()?;
            let r = String::from_utf8_lossy(&bytes).trim().to_string();
            return Some(if r.starts_with("ref:") {
                r.rsplit('/').next().unwrap_or(&r).to_string()
            } else {
                r.chars().take(8).collect()
            });
        }
        if !p.pop() {
            return None;
        }
    }
}

const MAC_TOOLS: &[&str] = &[
    "brew", "git", "gh", "python3", "uv", "node", "npm", "pnpm", "deno", "cargo", "rustup", "go",
    "java", "cmake", "rg", "fd", "jq", "fzf", "ffmpeg", "docker", "kubectl", "ssh", "curl", "claude",
    "code", "ollama", "gsed", "gdate", "coreutils",
];
const MAC_RULES: &[&str] = &[
    "- macOS 自帶的是 BSD 版命令，和 GNU/Linux 不一樣：sed -i 要寫成 sed -i ''；date 用 -v 加減時間（沒有 -d）；stat 用 -f 格式（沒有 -c）；沒有 /proc、free、ss、ip、systemctl、journalctl",
    "- 常用寫法：記憶體 vm_stat 和 sysctl -n hw.memsize；CPU sysctl -n machdep.cpu.brand_string、sysctl -n hw.ncpu；程序 ps aux、top -l 1 -n 10；監聽埠 lsof -nP -iTCP -sTCP:LISTEN；服務 launchctl list、brew services list；系統日誌 log show --last 10m；開啟檔案或網址 open；剪貼簿 pbcopy、pbpaste",
    "- 裝軟體用 Homebrew（brew install）；Python 用 python3（沒有 python 命令）",
];

/// PATH of a WezTerm that was started from the Dock may be without
/// Homebrew: add the usual places
fn mac_which(name: &str) -> bool {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.push("/opt/homebrew/bin".into());
    dirs.push("/usr/local/bin".into());
    dirs.push(home().join(".cargo").join("bin"));
    dirs.push(home().join(".local").join("bin"));
    dirs.iter().any(|d| is_executable(&d.join(name)))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

fn basename(path: &str) -> String {
    path.replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_lowercase()
}

fn describe_macos(ctx: &Value, lines: &mut Vec<String>) {
    let proc = basename(&get_str(ctx, "process"));
    let shell = if ["zsh", "bash", "sh", "fish"].contains(&proc.as_str()) {
        proc.clone()
    } else {
        basename(&std::env::var("SHELL").unwrap_or_else(|_| "zsh".into()))
    };
    let version = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        other => other,
    };
    lines.push(format!(
        "- 位置：macOS 本機（macOS {version}，{arch}），不是 Linux 伺服器，也不是 Windows"
    ));
    lines.push(format!(
        "- shell：{shell}{}",
        if shell == "zsh" { "（macOS 預設 shell）" } else { "" }
    ));
    lines.extend(MAC_RULES.iter().map(|s| s.to_string()));
    let has_tui = ctx.get("tui").map(truthy).unwrap_or(false);
    if !proc.is_empty()
        && !has_tui
        && !["zsh", "bash", "sh", "fish", "-zsh", "login"].contains(&proc.as_str())
    {
        lines.push(format!("- 注意：當前窗格前臺正在執行 {proc}，不是 shell 提示符"));
    }
    let tools: Vec<&str> = MAC_TOOLS.iter().copied().filter(|t| mac_which(t)).collect();
    lines.push(format!("- 已安裝的工具：{}", tools.join(", ")));
    lines.push(format!(
        "- 語言：LANG={}",
        std::env::var("LANG").unwrap_or_else(|_| "未設定".into())
    ));
    describe_cwd(ctx, lines);
}

#[cfg(windows)]
fn windows_version() -> (String, u32) {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let build: u32 = winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"))
        .ok()
        .and_then(|b| b.trim().parse().ok())
        .unwrap_or(0);
    let release = if build >= 22000 { "11" } else { "10" };
    (release.to_string(), build)
}

#[cfg(not(windows))]
fn windows_version() -> (String, u32) {
    (String::new(), 0)
}

fn describe_local(ctx: &Value, lines: &mut Vec<String>) {
    let env = get_str(ctx, "env");
    if env == "macos" || IS_MAC {
        describe_macos(ctx, lines);
        return;
    }
    let (release, build) = windows_version();
    let proc = basename(&get_str(ctx, "process"));
    let shell = if env == "pwsh" {
        "PowerShell 7（pwsh），用 PowerShell 語法"
    } else {
        "Git Bash（Git for Windows 自帶的 bash，MSYS2 執行時），這是本機預設 shell"
    };
    lines.push(format!(
        "- 位置：Windows 本機（Windows {release} build {build}，x64），不是 Linux 伺服器"
    ));
    lines.push(format!("- shell：{shell}"));
    if env != "pwsh" {
        let (have, missing): (Vec<&str>, Vec<&str>) =
            LINUX_COMMANDS.iter().copied().partition(|c| commands().exists(c));
        lines.push("- 注意：這是 Git for Windows 精簡版 MSYS2，不是完整 Linux，很多 Linux 命令沒有".into());
        lines.push(format!("- 已實測存在的常用命令：{}", have.join(" ")));
        lines.push(format!("- 已實測【不存在】的命令（絕對不要使用）：{}", missing.join(" ")));
        lines.extend(local_bash_rules(ctx));
    }
    // With a TUI, describe_tui tells about it (process may then be just a
    // child of the TUI, such as the bash that Claude Code runs commands in)
    let has_tui = ctx.get("tui").map(truthy).unwrap_or(false);
    if !proc.is_empty()
        && !has_tui
        && !["bash", "sh", "pwsh", "powershell"].iter().any(|p| proc.starts_with(p))
    {
        lines.push(format!("- 注意：當前窗格前臺正在執行 {proc}，不是 shell 提示符"));
    }
    let tools: Vec<&str> = LOCAL_TOOLS.iter().copied().filter(|t| commands().exists(t)).collect();
    lines.push(format!("- 已安裝的工具：{}", tools.join(", ")));
    let mut tz = format!("- 時區：{}", local_time_text());
    if env != "pwsh" {
        tz.push_str(
            "。Git for Windows 沒有 zoneinfo，臨時換時區只能用 POSIX 寫法（如 TZ=UTC0、TZ=JST-9），\
             不要寫 TZ=Asia/Taipei 這類名稱",
        );
    }
    lines.push(tz);
    let lang = get_str(ctx, "lang");
    if !lang.is_empty() {
        lines.push(format!("- 語言：LANG={lang}"));
    }
    describe_cwd(ctx, lines);
}

fn describe_cwd(ctx: &Value, lines: &mut Vec<String>) {
    let raw = get_str(ctx, "cwd");
    let cwd = if cfg!(windows) { win_path(&raw) } else { raw };
    if cwd.is_empty() {
        return;
    }
    let path = Path::new(&cwd);
    if !path.is_dir() {
        lines.push(format!("- 當前目錄：{cwd}"));
        return;
    }
    lines.push(format!("- 當前目錄：{cwd}"));
    let mut entries: Vec<String> = std::fs::read_dir(path)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    entries.sort();
    let kinds: BTreeSet<&str> = PROJECT_MARKERS
        .iter()
        .filter(|(file, _)| entries.iter().any(|e| e == file))
        .map(|(_, kind)| *kind)
        .collect();
    if !kinds.is_empty() {
        lines.push(format!(
            "- 當前目錄專案型別：{}",
            kinds.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    if let Some(branch) = git_branch(path) {
        lines.push(format!("- git 倉庫，當前分支：{branch}"));
    }
    let shown: Vec<String> = entries
        .iter()
        .take(40)
        .map(|e| {
            if path.join(e).is_dir() {
                format!("{e}/")
            } else {
                e.clone()
            }
        })
        .collect();
    if !shown.is_empty() {
        lines.push(format!(
            "- 當前目錄內容（前 40 項）：{}{}",
            shown.join("  "),
            if entries.len() > 40 { " …" } else { "" }
        ));
    }
}

fn describe_remote(ctx: &Value, lines: &mut Vec<String>) {
    match ctx.get("ssh") {
        Some(ssh) if truthy(ssh) => {
            let user = ssh.get("user").map(text_of).unwrap_or_else(|| "?".into());
            lines.push(format!(
                "- 位置：透過 WezTerm SSH Domain 連線的遠端伺服器（{}，登入使用者 {user}）",
                get_str(ctx, "domain")
            ));
        }
        _ => lines.push("- 位置：遠端 Linux/Unix 伺服器（從本機終端 ssh 連線）".into()),
    }
    let env_var = ctx
        .get("user_vars")
        .and_then(|u| u.get("WEZ_ENV"))
        .map(text_of)
        .unwrap_or_default();
    if !env_var.is_empty() {
        let kv: HashMap<&str, &str> = env_var
            .split(';')
            .filter_map(|item| item.split_once('='))
            .collect();
        let names = [
            ("os", "系統"),
            ("arch", "架構"),
            ("user", "當前使用者"),
            ("shell", "shell"),
            ("pkg", "包管理器"),
            ("init", "服務管理"),
            ("tools", "已安裝的工具"),
            ("host", "主機名"),
            ("lang", "語言（LANG）"),
            ("tz", "shell 時區（TZ）"),
            ("systz", "系統時區（cron、systemd、日誌按它記錄）"),
        ];
        for (k, label) in names {
            if let Some(v) = kv.get(k).filter(|v| !v.is_empty()) {
                lines.push(format!("- {label}：{v}"));
            }
        }
        if kv.get("uid") == Some(&"0") {
            lines.push("- 當前是 root，命令不要加 sudo".into());
        }
    } else {
        lines.push(
            "- 伺服器未上報系統資訊，請根據螢幕輸出（提示符、登入資訊）推斷系統與使用者；推斷不出時按 Debian 13 處理"
                .into(),
        );
    }
    let cwd = get_str(ctx, "cwd");
    if !cwd.is_empty() {
        lines.push(format!("- 當前目錄：{cwd}"));
    }
}

fn build_env_text(ctx: &Value, screen_lines: usize) -> String {
    let mut lines = vec![];
    if get_str(ctx, "env") == "linux" {
        describe_remote(ctx, &mut lines);
    } else {
        describe_local(ctx, &mut lines);
    }
    let title = get_str(ctx, "title");
    if !title.is_empty() {
        lines.push(format!("- 窗格標題：{}", ipv4_re().replace_all(&title, "<IP>")));
    }
    let screen = redact(&get_str(ctx, "screen"));
    let screen = &screen[screen.len().saturating_sub(screen_lines)..];
    if !screen.is_empty() {
        lines.push(String::new());
        lines.push("【螢幕最近輸出（已脫敏，最後一行通常是當前提示符）】".into());
        lines.extend(screen.iter().cloned());
    }
    if let Some(Value::Array(snippets)) = ctx.get("snippets") {
        if !snippets.is_empty() {
            lines.push(String::new());
            lines.push("【使用者收藏的命令（分組 | 名稱 | 命令）】".into());
            for s in snippets.iter().take(80) {
                lines.push(format!(
                    "{} | {} | {}",
                    s.get("group").map(text_of).unwrap_or_else(|| "None".into()),
                    s.get("name").map(text_of).unwrap_or_else(|| "None".into()),
                    s.get("cmd").map(text_of).unwrap_or_else(|| "None".into())
                ));
            }
        }
    }
    lines.join("\n")
}

const QUOTE_BAD: &str = "pwsh 的 -Command 用了雙引號";

/// Checks the commands of the AI. For the local bash, whether its programs
/// are there; remote and PowerShell can't be checked and stay as they are.
/// In a TUI: only the ! commands that run in the local Git Bash; slash
/// commands, # notes of keys and prompts aren't checked.
/// Returns (the usable commands, {dropped command: [problems]}).
fn check_commands(ctx: &Value, raw: Option<&Value>) -> (Vec<Value>, Vec<(String, Vec<String>)>) {
    let tui_id = ctx.get("tui").and_then(|t| t.get("id")).map(text_of).unwrap_or_default();
    let verify = get_str(ctx, "env") == "gitbash";
    let to_check = |cmd: &str| -> Option<String> {
        if tui_id.is_empty() || tui_id == "other" || tui_id == "tmux" {
            return Some(cmd.to_string());
        }
        if TUI_BASH_PREFIX.contains(&tui_id.as_str()) {
            if let Some(rest) = cmd.strip_prefix('!') {
                return Some(rest.trim().to_string());
            }
        }
        None
    };
    let mut good = vec![];
    let mut bad: Vec<(String, Vec<String>)> = vec![];
    let items = match raw {
        Some(Value::Array(items)) => items.clone(),
        _ => vec![],
    };
    for c in items.iter().filter(|c| c.is_object()) {
        let mut cmd = get_str(c, "cmd").trim().to_string();
        if cmd.is_empty() {
            continue;
        }
        let mut check = if verify { to_check(&cmd).filter(|s| !s.is_empty()) } else { None };
        if let Some(chk) = check.clone() {
            let fixed = fix_native_args(&chk);
            if fixed != chk {
                // Fixed where it is clear how (keeping the ! of a TUI)
                let keep = cmd.chars().count() - chk.chars().count();
                cmd = format!("{}{fixed}", cmd.chars().take(keep).collect::<String>());
                check = Some(fixed);
            }
        }
        let mut problems = check.as_deref().map(missing_commands).unwrap_or_default();
        if check.as_deref().map(pwsh_quote_problem).unwrap_or(false) {
            problems.push(QUOTE_BAD.to_string());
        }
        if !problems.is_empty() {
            if let Some(entry) = bad.iter_mut().find(|(c, _)| *c == cmd) {
                entry.1 = problems;
            } else {
                bad.push((cmd, problems));
            }
        } else {
            good.push(json!({
                "cmd": cmd,
                "desc": get_str(c, "desc").trim(),
                "danger": c.get("danger").map(truthy).unwrap_or(false),
            }));
        }
    }
    (good, bad)
}

/// Like updating a dict: a command dropped again keeps the newer problems
fn merge_bad(bad: &mut Vec<(String, Vec<String>)>, more: Vec<(String, Vec<String>)>) {
    for (cmd, problems) in more {
        match bad.iter_mut().find(|(c, _)| *c == cmd) {
            Some(entry) => entry.1 = problems,
            None => bad.push((cmd, problems)),
        }
    }
}

/// The reasons of what was dropped, for the AI to answer again
fn retry_note(bad: &[(String, Vec<String>)]) -> String {
    let problems: BTreeSet<&str> = bad.iter().flat_map(|(_, ps)| ps.iter().map(|s| s.as_str())).collect();
    let mut notes = vec![];
    let names: Vec<&str> = problems.iter().copied().filter(|p| *p != QUOTE_BAD).collect();
    if !names.is_empty() {
        notes.push(format!(
            "你用了本機不存在的命令 {}，已實測不可用，請只用環境資訊裡確認存在的命令或 Windows 自帶命令",
            names.join(", ")
        ));
    }
    if problems.contains(QUOTE_BAD) {
        notes.push(
            "pwsh 的 -Command 引數放在了雙引號裡，裡面的 $ 會先被 bash 展開、結尾的 \\\" 會把引號轉義掉，\
             外層必須改成單引號 pwsh -NoProfile -Command '...'，PowerShell 裡面的字串用雙引號；\
             能用 bash 或 Windows 自帶命令做到的，就不要用 pwsh"
                .to_string(),
        );
    }
    format!("（注意：上一輪的候選不能用：{}。請重新回答。）", notes.join("；"))
}

/// The answer in the language of the question (models often ignore it when
/// only the system prompt says so): all ASCII is English; Han without kana
/// is Chinese; anything else in the language of the question. The
/// <placeholders> too, or English questions get <容器名>.
fn lang_hint_for(query: &str, field: &str) -> String {
    if query.is_ascii() {
        return format!("\n\n(Write {field} and every <placeholder> in English.)");
    }
    let han = query.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c));
    let kana = query.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c));
    if han && !kana {
        // Which Chinese is decided here: left to the model, a question in
        // simplified Chinese got answers in traditional now and then (261217)
        if traditional_chinese(query) {
            format!("\n\n（{field} 一律用繁體中文寫。）")
        } else {
            format!("\n\n（{field} 一律用简体中文写。）")
        }
    } else {
        format!("\n\n(Write {field} and every <placeholder> in the language of the question.)")
    }
}

/// Common characters that are written differently in the two scripts, in
/// pairs: simplified, traditional
const HAN_PAIRS: &[(char, char)] = &[
    ('这', '這'), ('个', '個'), ('们', '們'), ('来', '來'), ('说', '說'), ('时', '時'),
    ('会', '會'), ('过', '過'), ('还', '還'), ('发', '發'), ('问', '問'), ('题', '題'),
    ('对', '對'), ('进', '進'), ('么', '麼'), ('国', '國'), ('门', '門'), ('开', '開'),
    ('关', '關'), ('里', '裡'), ('没', '沒'), ('现', '現'), ('网', '網'), ('络', '絡'),
    ('设', '設'), ('请', '請'), ('为', '為'), ('样', '樣'), ('让', '讓'), ('给', '給'),
    ('应', '應'), ('该', '該'), ('内', '內'), ('盘', '盤'), ('间', '間'), ('录', '錄'),
    ('载', '載'), ('删', '刪'), ('脚', '腳'), ('码', '碼'), ('数', '數'), ('据', '據'),
    ('终', '終'), ('输', '輸'), ('错', '錯'), ('误', '誤'), ('运', '運'),
    ('权', '權'), ('换', '換'), ('压', '壓'), ('缩', '縮'),
    ('启', '啟'), ('动', '動'), ('装', '裝'), ('统', '統'), ('机', '機'), ('电', '電'),
    ('脑', '腦'), ('软', '軟'), ('夹', '夾'), ('档', '檔'), ('试', '試'),
    ('杀', '殺'), ('库', '庫'),
];

/// Whether a question in Chinese is in traditional characters: by the
/// characters that differ, else by the language of the menus
fn traditional_chinese(query: &str) -> bool {
    let (mut simplified, mut traditional) = (0, 0);
    for c in query.chars() {
        for &(s, t) in HAN_PAIRS {
            if c == s {
                simplified += 1;
            } else if c == t {
                traditional += 1;
            }
        }
    }
    if simplified != traditional {
        return traditional > simplified;
    }
    t("", "tw", "cn") == "tw"
}

/// Reads a JSON file that WezTerm wrote for us, and removes it
fn take_json_file(path: &str) -> R<Value> {
    let text = std::fs::read_to_string(path);
    let _ = std::fs::remove_file(path);
    let text = text.map_err(|e| AiError::Other(format!("{path}: {e}")))?;
    serde_json::from_str(&text).map_err(|e| AiError::Other(format!("{path}: {e}")))
}

struct AskArgs {
    env: String,
    cwd: String,
    ctx: Option<String>,
    debug: bool,
    query: String,
}

fn cmd_ask(args: AskArgs) -> R<Value> {
    let cfg = load_config(true)?;
    let mut ctx = json!({"env": args.env, "cwd": args.cwd});
    if let Some(file) = &args.ctx {
        if let Value::Object(extra) = take_json_file(file)? {
            for (k, v) in extra {
                ctx[k] = v;
            }
        }
    }
    let env_text = build_env_text(&ctx, 40);
    if args.debug {
        eprintln!("{env_text}");
    }
    let mut system = ASK_SYSTEM
        .replace("{tz}", &local_time_text())
        .replace("{env}", &env_text);
    let tui_text = describe_tui(&ctx);
    if !tui_text.is_empty() {
        system.push('\n');
        system.push_str(&tui_text);
        if args.debug {
            eprintln!("{tui_text}");
        }
    }
    let lang_hint = lang_hint_for(&args.query, "desc");
    let ask_once = |query: &str| -> R<(Vec<Value>, Vec<(String, Vec<String>)>)> {
        let result = chat(
            &cfg,
            &cfg.model,
            &system,
            &format!("{query}{lang_hint}"),
            1500,
            "low",
            Duration::from_secs(40),
            &[],
        )?;
        if !result.is_object() {
            return other(t(
                "The AI returned JSON that is not an object",
                "AI 返回的 JSON 不是物件",
                "AI 返回的 JSON 不是对象",
            ));
        }
        Ok(check_commands(&ctx, result.get("commands")))
    };
    let (mut commands, mut bad) = ask_once(&args.query)?;
    if !bad.is_empty() && commands.len() < 2 {
        // Too many were dropped: tell the AI what was found and ask again
        let feedback = format!("{}\n\n{}", args.query, retry_note(&bad));
        let (retry, bad2) = ask_once(&feedback)?;
        let have: Vec<String> = commands.iter().map(|c| get_str(c, "cmd")).collect();
        commands.extend(retry.into_iter().filter(|c| !have.contains(&get_str(c, "cmd"))));
        merge_bad(&mut bad, bad2);
    }
    if args.debug && !bad.is_empty() {
        eprintln!("剔除：{bad:?}");
    }
    Ok(json!({"ok": true, "commands": commands, "dropped": bad.len()}))
}

// ---------------------------------------------------------------- chat (the sidebar, 261202)

const CHAT_SYSTEM: &str = r##"你是 WezTerm 終端右側側邊欄裡的 AI 助手，和使用者多輪對話，幫使用者在左邊的終端裡把事情做完。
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
- 只輸出 JSON：{"reply":"...","commands":[{"cmd":"...","desc":"...","danger":false}]}"##;

/// At most this many of the earlier messages go along
const CHAT_HISTORY: usize = 16;

/// The conversation as WezTerm keeps it → the messages of the API. The
/// answers of the AI become the JSON it wrote, to keep it to that format.
fn chat_history(messages: Option<&Value>) -> Vec<Value> {
    let messages = match messages {
        Some(Value::Array(m)) => m.as_slice(),
        _ => &[],
    };
    let mut out: Vec<(String, String)> = vec![];
    for m in &messages[messages.len().saturating_sub(CHAT_HISTORY)..] {
        match get_str(m, "role").as_str() {
            "user" => out.push(("user".into(), get_str(m, "content"))),
            "assistant" => out.push(("assistant".into(), answer_json(m))),
            _ => {}
        }
    }
    // No two user messages in a row (after an error without an answer): merge them
    let mut merged: Vec<(String, String)> = vec![];
    for (role, content) in out {
        match merged.last_mut() {
            Some(last) if last.0 == role => {
                last.1.push('\n');
                last.1.push_str(&content);
            }
            _ => merged.push((role, content)),
        }
    }
    if merged.first().map(|m| m.0 != "user").unwrap_or(false) {
        merged.remove(0);
    }
    merged
        .into_iter()
        .map(|(role, content)| json!({"role": role, "content": content}))
        .collect()
}

/// An earlier answer as the AI is asked to write it: reply first, then the
/// commands with cmd, desc, danger, as snip_ai.py wrote it. Written out by
/// hand, as serde_json puts the keys of an object in alphabetical order;
/// with commands first, the second question got plain text instead of JSON
/// much more often (261217, DeepSeek).
fn answer_json(m: &Value) -> String {
    let s = |v: &str| Value::String(v.to_string()).to_string();
    let commands: Vec<String> = match m.get("commands") {
        Some(Value::Array(items)) => items
            .iter()
            .map(|c| {
                format!(
                    "{{\"cmd\": {}, \"desc\": {}, \"danger\": {}}}",
                    s(&get_str(c, "cmd")),
                    s(&get_str(c, "desc")),
                    c.get("danger").map(truthy).unwrap_or(false)
                )
            })
            .collect(),
        _ => vec![],
    };
    format!(
        "{{\"reply\": {}, \"commands\": [{}]}}",
        s(&get_str(m, "reply")),
        commands.join(", ")
    )
}

fn string_list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(items)) => items
            .iter()
            .map(text_of)
            .filter(|s| !s.trim().is_empty())
            .collect(),
        _ => vec![],
    }
}

fn last_n(items: &[String], n: usize) -> String {
    items[items.len().saturating_sub(n)..].join("；")
}

fn cmd_chat(req_file: &str, debug: bool) -> R<Value> {
    let req = take_json_file(req_file)?;
    let lang = get_str(&req, "lang");
    if !lang.is_empty() {
        *LANG.lock().unwrap() = lang;
    }
    let cfg = load_config(true)?;
    let mut ctx = match req.get("ctx") {
        Some(Value::Object(o)) => Value::Object(o.clone()),
        _ => json!({}),
    };
    if ctx.get("env").is_none() {
        ctx["env"] = json!(if IS_MAC { "macos" } else { "gitbash" });
    }
    let query = get_str(&req, "query").trim().to_string();
    if query.is_empty() {
        return other(t("The question is empty", "問題是空的", "问题是空的"));
    }
    let env_text = build_env_text(&ctx, 80);
    let mut system = CHAT_SYSTEM
        .replace("{tz}", &local_time_text())
        .replace("{env}", &env_text);
    let tui_text = describe_tui(&ctx);
    if !tui_text.is_empty() {
        // ASK_TUI_RULES is about cmd: the commands of chat are commands[].cmd, so it holds
        system.push('\n');
        system.push_str(&tui_text);
    }
    if debug {
        eprintln!("{system}");
    }
    let mut user = query.clone();
    let filled = string_list(req.get("filled"));
    if !filled.is_empty() {
        user.push_str(&format!(
            "\n\n（上一輪我把這些命令填進了終端：{}。執行結果看【螢幕最近輸出】。）",
            last_n(&filled, 5)
        ));
    }
    let ran = string_list(req.get("ran"));
    if !ran.is_empty() {
        user.push_str(&format!(
            "\n\n（剛才在終端執行了：{}。執行結果看【螢幕最近輸出】。）",
            last_n(&ran, 5)
        ));
    }
    user.push_str(&lang_hint_for(&query, "\"reply\", \"desc\""));
    let history = chat_history(req.get("messages"));

    let chat_once = |text: &str| -> R<(String, Vec<Value>, Vec<(String, Vec<String>)>)> {
        let result = chat(
            &cfg,
            &cfg.model,
            &system,
            text,
            2000,
            "low",
            Duration::from_secs(60),
            &history,
        )?;
        if !result.is_object() {
            return other(t(
                "The AI returned JSON that is not an object",
                "AI 返回的 JSON 不是物件",
                "AI 返回的 JSON 不是对象",
            ));
        }
        let (commands, bad) = check_commands(&ctx, result.get("commands"));
        Ok((get_str(&result, "reply").trim().to_string(), commands, bad))
    };

    let (mut reply, mut commands, mut bad) = chat_once(&user)?;
    if !bad.is_empty() && commands.is_empty() {
        let (reply2, commands2, bad2) = chat_once(&format!("{user}\n\n{}", retry_note(&bad)))?;
        if !reply2.is_empty() {
            reply = reply2;
        }
        commands = commands2;
        merge_bad(&mut bad, bad2);
    }
    if debug && !bad.is_empty() {
        eprintln!("剔除：{bad:?}");
    }
    if reply.is_empty() && commands.is_empty() {
        return other(t("The AI gave no answer", "AI 沒有給出回答", "AI 没有给出回答"));
    }
    commands.truncate(5);
    Ok(json!({"ok": true, "reply": reply, "commands": commands, "dropped": bad.len()}))
}

// ---------------------------------------------------------------- analyze

/// Not typed by a person: what tools leave behind when they restore options
/// of the shell, and "Function Key N" of some input methods
fn noise_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"^(set [+-]o \S+|shopt -[su] \S+|history( -[acrw])*)$|Function Key \d").unwrap()
    })
}

/// ~/.bash_history (lines starting with # are timestamps of HISTTIMEFORMAT)
/// and ~/.zsh_history (": time:0;command" in the extended format)
fn read_history() -> Vec<String> {
    let mut lines = vec![];
    let read = |name: &str| {
        std::fs::read(home().join(name))
            .map(|b| String::from_utf8_lossy(&b).to_string())
            .ok()
    };
    if let Some(text) = read(".bash_history") {
        lines.extend(text.lines().filter(|l| !l.starts_with('#')).map(str::to_string));
    }
    if let Some(text) = read(".zsh_history") {
        let re = regex::Regex::new(r"^: \d+:\d+;").unwrap();
        lines.extend(text.lines().map(|l| re.replace(l, "").to_string()));
    }
    lines
}

fn read_usage() -> Vec<Value> {
    std::fs::read_to_string(ai_dir().join("usage.jsonl"))
        .map(|text| {
            text.lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn sanitize(cmd: &str) -> Option<String> {
    let cmd = cmd.trim();
    if cmd.is_empty() || cmd.chars().count() > 400 || noise_re().is_match(cmd) || secret_re().is_match(cmd) {
        return None;
    }
    Some(ipv4_re().replace_all(cmd, "<IP>").to_string())
}

/// Counts in the order things were first seen, like Python's Counter
struct Counter<K> {
    counts: Vec<(K, usize)>,
    index: HashMap<K, usize>,
}

impl<K: std::hash::Hash + Eq + Clone> Counter<K> {
    fn new() -> Self {
        Self {
            counts: vec![],
            index: HashMap::new(),
        }
    }

    fn add(&mut self, key: K) {
        match self.index.get(&key) {
            Some(&i) => self.counts[i].1 += 1,
            None => {
                self.index.insert(key.clone(), self.counts.len());
                self.counts.push((key, 1));
            }
        }
    }

    fn most_common(&self, n: usize) -> Vec<(K, usize)> {
        let mut all = self.counts.clone();
        all.sort_by(|a, b| b.1.cmp(&a.1));
        all.truncate(n);
        all
    }

    fn total(&self) -> usize {
        self.counts.iter().map(|(_, n)| n).sum()
    }
}

const ANALYZE_SYSTEM: &str = r##"你幫使用者整理終端常用命令，生成命令面板的分組。
{who}
輸入是使用者的命令歷史（已脫敏，IP 替換為 <IP>）及出現次數，以及在命令面板裡選用過的命令。

要求：
- 找出真正常用、值得收藏的命令，按用途分 3~8 組，每組 3~15 條；忽略 cd/ls/clear/exit 這類過於簡單的命令和明顯的打錯。
- 相似命令合併成通用寫法，變化部分用 <尖括號> 佔位（如 docker logs -f <容器名>）。
- 使用者已有的手寫命令（下面列出）不要重複收錄。
- group：分組名，用{lang}，以「AI·」開頭；env：適用環境陣列，取值 linux / gitbash / pwsh / macos，通用指令可省略。
- name：簡短名稱，用{lang}（中文 ≤12 字，英文 ≤5 個詞）；run：唯讀且無需填引數的指令為 true，其餘為 false。
- 只輸出 JSON：{"groups":[{"group":"AI·...","env":["linux"],"items":[{"name":"...","cmd":"...","run":false}]}],
  "summary":"用{lang}寫 2~4 句，總結使用者的指令使用習慣與建議"}"##;

const VALID_ENVS: &[&str] = &["linux", "gitbash", "pwsh", "macos"];

fn lua_str(s: &str) -> String {
    let s = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\r', "\\r")
        .replace('\n', "\\n");
    format!("\"{s}\"")
}

fn write_ai_snippets(groups: &[Value], summary: &str) -> std::io::Result<PathBuf> {
    let mut out = vec![
        "-- Written by WezTerm (__ai analyze), and again the next time: do not edit".to_string(),
        format!("-- {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S")),
    ];
    for line in summary.lines() {
        out.push(format!("-- {line}"));
    }
    out.push("return {".into());
    for g in groups {
        let env: Vec<String> = match g.get("env") {
            Some(Value::Array(e)) => e
                .iter()
                .map(text_of)
                .filter(|e| VALID_ENVS.contains(&e.as_str()))
                .collect(),
            _ => vec![],
        };
        let env_part = if env.is_empty() {
            String::new()
        } else {
            format!(
                ", env = {{ {} }}",
                env.iter().map(|e| lua_str(e)).collect::<Vec<_>>().join(", ")
            )
        };
        let group = g.get("group").map(text_of).unwrap_or_else(|| "AI".into());
        out.push(format!("  {{ group = {}{env_part}, items = {{", lua_str(&group)));
        if let Some(Value::Array(items)) = g.get("items") {
            for it in items {
                let cmd = get_str(it, "cmd").trim().to_string();
                if cmd.is_empty() {
                    continue;
                }
                let name = it.get("name").map(text_of).unwrap_or_else(|| cmd.clone());
                let run = if it.get("run").map(truthy).unwrap_or(false) { ", run = true" } else { "" };
                out.push(format!(
                    "    {{ name = {}, cmd = {}{run} }},",
                    lua_str(&name.chars().take(30).collect::<String>()),
                    lua_str(&cmd)
                ));
            }
        }
        out.push("  } },".into());
    }
    out.push("}".into());
    let path = ai_dir().join("snippets_ai.lua");
    let tmp = ai_dir().join("snippets_ai.lua.tmp");
    std::fs::write(&tmp, out.join("\n") + "\n")?;
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

fn wait_for_enter(prompt: &str) -> bool {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    matches!(std::io::stdin().read_line(&mut line), Ok(n) if n > 0)
}

fn cmd_analyze(pause: bool) -> R<()> {
    let cfg = load_config(true)?;
    println!("{}", t("Reading the history of commands…", "讀取命令歷史…", "读取命令历史…"));
    let raw = read_history();
    let mut counter = Counter::new();
    let mut dropped = 0;
    for line in &raw {
        match sanitize(line) {
            Some(s) => counter.add(s),
            None => dropped += !line.trim().is_empty() as usize,
        }
    }
    let mut usage = Counter::new();
    for u in read_usage() {
        if let Some(s) = sanitize(&get_str(&u, "cmd")) {
            let env = u.get("env").filter(|e| truthy(e)).map(text_of).unwrap_or_else(|| "?".into());
            usage.add((env, s));
        }
    }
    let top = counter.most_common(400);
    let line = t(
        "History: {} lines, {} different commands, {} skipped as noise or possible secrets; used from the panel: {}",
        "歷史 {} 行，去重後 {} 條，跳過噪聲或可能含金鑰的 {} 行；面板使用記錄 {} 次",
        "历史 {} 行，去重后 {} 条，跳过噪声或可能含密钥的 {} 行；面板使用记录 {} 次",
    );
    println!(
        "{}",
        fill(&line, &[&raw.len(), &counter.counts.len(), &dropped, &usage.total()])
    );
    if top.is_empty() && usage.counts.is_empty() {
        println!("{}", t("There are no commands to look at.", "沒有可分析的命令。", "没有可分析的命令。"));
        return Ok(());
    }

    let mut existing = String::new();
    if let Ok(text) = std::fs::read_to_string(home().join(".wezterm_snippets.lua")) {
        // cmd can be '...', "..." or [[...]]
        let re = regex::Regex::new(r#"(?s)cmd\s*=\s*(?:'(.*?)'|"(.*?)"|\[\[(.*?)\]\])"#).unwrap();
        existing = re
            .captures_iter(&text)
            .map(|c| {
                c.get(1)
                    .or_else(|| c.get(2))
                    .or_else(|| c.get(3))
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join("\n");
    }

    let mut parts = vec!["## 本機命令歷史（次數\t命令）".to_string()];
    parts.extend(top.iter().map(|(c, n)| format!("{n}\t{c}")));
    parts.push(String::new());
    parts.push("## 命令面板使用記錄（次數\t環境\t命令）".into());
    parts.extend(
        usage
            .most_common(200)
            .iter()
            .map(|((e, c), n)| format!("{n}\t{e}\t{c}")),
    );
    parts.push(String::new());
    parts.push("## 使用者已有的手寫命令（不要重複）".into());
    parts.push(existing);
    let payload = parts.join("\n");
    let _ = std::fs::create_dir_all(ai_dir());
    let _ = std::fs::write(ai_dir().join("last_payload.txt"), &payload);
    let line = t(
        "{} commands of the history and {} of the panel will be sent to {} ({}). \
         What is sent is in ~/.wezterm-ai/last_payload.txt, if you want to check it first",
        "將傳送 {} 條歷史命令 + {} 條面板記錄到 {}（{}）（內容已存 ~/.wezterm-ai/last_payload.txt，可先檢查）",
        "将发送 {} 条历史命令 + {} 条面板记录到 {}（{}）（内容已存 ~/.wezterm-ai/last_payload.txt，可先检查）",
    );
    println!(
        "{}",
        fill(
            &line,
            &[&top.len(), &usage.counts.len(), &service_name(&cfg), &cfg.analyze_model]
        )
    );
    if pause
        && !wait_for_enter(&t(
            "Enter to go on, Ctrl+C to cancel… ",
            "按 Enter 繼續，Ctrl+C 取消… ",
            "按 Enter 继续，Ctrl+C 取消… ",
        ))
    {
        println!("\n{}", t("Cancelled.", "已取消。", "已取消。"));
        return Ok(());
    }
    let line = t(
        "{} is working on it, usually for 20 to 60 seconds…",
        "呼叫 {} 分析中（通常 20~60 秒）…",
        "正在用 {} 分析（通常 20~60 秒）…",
    );
    println!("{}", fill(&line, &[&cfg.analyze_model]));
    let started = Instant::now();
    let who = if IS_MAC {
        "使用者環境：macOS 本機（zsh）+ 可能經 SSH 連線的 Linux 伺服器。本機命令用 zsh/bash 寫法和 macOS 自帶的 BSD 工具。"
    } else {
        "使用者環境：Windows 本機（預設 shell 是 Git Bash，MSYS2 執行時）+ 可能經 SSH 連線的 Linux 伺服器。\n\
         本機命令一律用 bash 寫法；只有 Windows 專屬操作才用 pwsh -NoProfile -Command '...'（外層單引號）。"
    };
    let system = ANALYZE_SYSTEM
        .replace("{who}", who)
        .replace("{lang}", &t("英文", "繁體中文", "簡體中文"));
    let result = chat(
        &cfg,
        &cfg.analyze_model,
        &system,
        &payload,
        16000,
        "high",
        Duration::from_secs(300),
        &[],
    )?;
    let groups = match result.get("groups") {
        Some(Value::Array(g)) => g.clone(),
        _ => vec![],
    };
    let summary = get_str(&result, "summary");
    let path = write_ai_snippets(&groups, &summary).map_err(|e| AiError::Other(e.to_string()))?;
    let items: usize = groups
        .iter()
        .map(|g| g.get("items").and_then(|i| i.as_array()).map(|i| i.len()).unwrap_or(0))
        .sum();
    let line = t(
        "Done in {} s: {} groups, {} commands → {}",
        "完成（{} 秒）：生成 {} 個分組，{} 條命令 → {}",
        "完成（{} 秒）：生成 {} 个分组，{} 条命令 → {}",
    );
    println!(
        "{}",
        fill(
            &line,
            &[&started.elapsed().as_secs(), &groups.len(), &items, &path.display()]
        )
    );
    if !summary.is_empty() {
        println!("\n{summary}");
    }
    Ok(())
}

/// Puts the values into the {} of a text, in order
fn fill(text: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::new();
    let mut values = values.iter();
    let mut rest = text;
    while let Some(i) = rest.find("{}") {
        out.push_str(&rest[..i]);
        if let Some(v) = values.next() {
            out.push_str(&v.to_string());
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------- settings

/// How to order the models (261215): services list dozens, so those to chat
/// with come first, newer versions above, better tiers of a version above;
/// speech, images, embeddings and the like go apart (others): the settings
/// don't list them, yet entering one isn't wrong
const NOT_CHAT_WORDS: &[&str] = &[
    "tts", "whisper", "transcri", "embed", "image", "dall", "sora", "realtime", "audio",
    "moderation", "live", "translate", "davinci", "babbage", "rerank", "speech",
];
/// For special purposes: after the general ones
const SPECIAL_WORDS: &[&str] = &["healthcare", "codex", "search", "latest"];
const TIER_RANK: &[(&str, u8)] = &[
    ("ultra", 0), ("max", 0), ("astra", 0), ("opus", 0), ("pro", 1), ("plus", 2), ("sol", 2),
    ("large", 2), ("sonnet", 3), ("terra", 4), ("medium", 4), ("mini", 5), ("luna", 5),
    ("flash", 5), ("haiku", 5), ("small", 5), ("air", 5), ("lite", 6), ("nano", 6), ("tiny", 6),
];

/// gpt-5.5-2026-04-23, gpt-4-0613: snapshots of a version
fn snapshot_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"-(\d{4}-\d{2}-\d{2}|\d{4})$").unwrap())
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    special: bool,
    no_version: bool,
    version: Vec<i128>,
    tier: u8,
    snapshot: bool,
    newer: i128,
    id: String,
}

fn model_rank(m: &Value) -> Rank {
    let id = get_str(m, "id");
    let last = id.rsplit('/').next().unwrap_or(&id).to_lowercase();
    let base = snapshot_re().replace(&last, "").to_string();
    let words: Vec<&str> = regex::Regex::new(r"[-_.:]+")
        .unwrap()
        .split(&base)
        .filter(|w| !w.is_empty())
        .collect();
    let num = regex::Regex::new(r"(\d+(?:\.\d+)*)").unwrap();
    let name = m.get("name").filter(|n| truthy(n)).map(text_of).unwrap_or_default();
    let v = num
        .captures(&base)
        .or_else(|| num.captures(&name))
        .map(|c| c[1].to_string());
    // Three parts, negated: 6.3 → (-6, -3, 0) comes before 6 → (-6, 0, 0)
    let version: Vec<i128> = match &v {
        Some(v) => {
            let mut parts: Vec<&str> = v.split('.').collect();
            parts.extend(["0", "0"]);
            parts
                .iter()
                .take(3)
                .map(|p| -p.parse::<i128>().unwrap_or(i128::MAX))
                .collect()
        }
        None => vec![],
    };
    let tier = words
        .iter()
        .find_map(|w| TIER_RANK.iter().find(|(t, _)| t == w).map(|(_, r)| *r))
        .unwrap_or(3);
    let special = words.iter().any(|w| SPECIAL_WORDS.iter().any(|s| w.starts_with(s)));
    let created = m
        .get("created")
        .and_then(|c| c.as_i64().or_else(|| c.as_f64().map(|f| f as i64)))
        .unwrap_or(0);
    Rank {
        special,
        no_version: v.is_none(),
        version,
        tier,
        snapshot: id != snapshot_re().replace(&id, ""),
        newer: -(created as i128),
        id,
    }
}

/// (the models to chat with, best first; the others)
fn list_models_split(cfg: &Cfg) -> R<(Vec<String>, Vec<String>)> {
    let data = api_request(cfg, "/models", None, Duration::from_secs(15))?;
    let items: Vec<Value> = match data.get("data") {
        Some(Value::Array(d)) => d
            .iter()
            .filter(|m| m.is_object() && m.get("id").map(truthy).unwrap_or(false))
            .cloned()
            .collect(),
        _ => vec![],
    };
    let split = regex::Regex::new(r"[-_.:/]+").unwrap();
    let (mut chat, mut others) = (vec![], vec![]);
    for m in items {
        let id = get_str(&m, "id").to_lowercase();
        if split
            .split(&id)
            .any(|w| NOT_CHAT_WORDS.iter().any(|n| w.starts_with(n)))
        {
            others.push(get_str(&m, "id"));
        } else {
            chat.push(m);
        }
    }
    chat.sort_by_cached_key(model_rank);
    others.sort();
    Ok((chat.iter().map(|m| get_str(m, "id")).collect(), others))
}

/// Whether address, key and model work: the list of models, or a very
/// short question when the service has no /models
fn check_connection(cfg: &Cfg) -> R<Value> {
    let start = Instant::now();
    let (models, others) = match list_models_split(cfg) {
        Ok((models, others)) => (Some(models), others),
        Err(AiError::Api { code, .. }) if code == 404 || code == 405 => (None, vec![]),
        Err(err) => return Err(err),
    };
    let every: Vec<String> = models.iter().flatten().chain(others.iter()).cloned().collect();
    let model_ok = if models.is_none() {
        let mut body = Map::new();
        body.insert("model".into(), json!(cfg.model));
        body.insert("messages".into(), json!([{"role": "user", "content": "ping"}]));
        body.insert("max_tokens".into(), json!(16));
        post_chat(cfg, &body, Duration::from_secs(30))?;
        true
    } else {
        every.is_empty() || every.contains(&cfg.model)
    };
    Ok(json!({
        "ms": start.elapsed().as_millis() as u64,
        "models": models.unwrap_or_default(),
        "others": others,
        "model": cfg.model,
        "model_ok": model_ok,
        "analyze_model": cfg.analyze_model,
        "analyze_ok": every.is_empty() || every.contains(&cfg.analyze_model),
    }))
}

/// The first 3 and the last 4 characters, such as sk-…a1b2
fn key_tail(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() > 12 {
        format!(
            "{}…{}",
            chars[..3].iter().collect::<String>(),
            chars[chars.len() - 4..].iter().collect::<String>()
        )
    } else {
        t("too short, is it right?", "太短，可能填錯了", "太短，可能填错了")
    }
}

fn cmd_models() -> R<Value> {
    // The list only needs the address and the key: a model is about to be picked from it
    let cfg = load_config(false)?;
    if cfg.base_url.is_empty() {
        return Err(no_url());
    }
    if cfg.api_key.is_empty() {
        return Err(no_key());
    }
    let (models, others) = list_models_split(&cfg)?;
    Ok(json!({"ok": true, "models": models, "others": others, "model": cfg.model,
              "analyze_model": cfg.analyze_model}))
}

fn cmd_test() -> R<Value> {
    let cfg = load_config(true)?;
    let mut result = check_connection(&cfg)?;
    result["ok"] = json!(true);
    result["key"] = json!(key_tail(&cfg.api_key));
    Ok(result)
}

/// What used to be in .env (with the key), for the settings to move into the config file
fn cmd_legacy() -> R<Value> {
    let mut own = read_own_settings();
    own.insert("ok".into(), json!(true));
    own.insert(
        "env_file".into(),
        json!(env_file_path().to_string_lossy().to_string()),
    );
    Ok(Value::Object(own))
}

// ---------------------------------------------------------------- main

fn usage() -> String {
    format!(
        "usage: wezterm-gui {COMMAND} chat --req FILE | ask [--env ENV] [--cwd DIR] [--ctx FILE] [--] QUERY \
         | analyze [--pause] | models | test | legacy"
    )
}

/// Runs `__ai ...` (args without the program and __ai); the exit code
/// The language of `t`: the one of the menus (a command started by WezTerm
/// has no config loaded)
pub(crate) fn set_language() {
    *LANG.lock().unwrap() = read_language();
}

pub fn run(args: Vec<String>) -> i32 {
    set_language();
    let mode = args.first().cloned().unwrap_or_default();
    let rest = &args[args.len().min(1)..];

    if mode == "analyze" {
        let pause = rest.iter().any(|a| a == "--pause");
        let mut code = 0;
        if let Err(err) = cmd_analyze(pause) {
            println!("{}{err}", t("It failed: ", "分析失敗：", "分析失败："));
            code = 1;
        }
        if pause {
            wait_for_enter(&format!(
                "\n{}",
                t("Enter to close… ", "按 Enter 關閉… ", "按 Enter 关闭… ")
            ));
        }
        return code;
    }

    let result = match mode.as_str() {
        "chat" => {
            let mut req = None;
            let mut debug = false;
            let mut it = rest.iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--req" => req = it.next().cloned(),
                    "--debug" => debug = true,
                    _ => {}
                }
            }
            match req {
                Some(req) => cmd_chat(&req, debug),
                None => other(usage()),
            }
        }
        "ask" => {
            let mut args = AskArgs {
                env: "gitbash".into(),
                cwd: String::new(),
                ctx: None,
                debug: false,
                query: String::new(),
            };
            let mut words = vec![];
            let mut it = rest.iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--env" => args.env = it.next().cloned().unwrap_or_default(),
                    "--cwd" => args.cwd = it.next().cloned().unwrap_or_default(),
                    "--ctx" => args.ctx = it.next().cloned(),
                    "--debug" => args.debug = true,
                    "--" => {
                        words.extend(it.by_ref().cloned());
                    }
                    other => words.push(other.to_string()),
                }
            }
            args.query = words.join(" ");
            if args.query.is_empty() {
                other(usage())
            } else {
                cmd_ask(args)
            }
        }
        "models" => cmd_models(),
        "test" => cmd_test(),
        "legacy" => cmd_legacy(),
        _ => {
            eprintln!("{}", usage());
            return 2;
        }
    };
    let out = match result {
        Ok(v) => v,
        Err(err) => {
            let mut v = json!({"ok": false, "error": err.to_string()});
            if matches!(err, AiError::Setup(_)) {
                v["code"] = json!("setup");
            }
            v
        }
    };
    println!("{out}");
    let _ = std::io::stdout().flush();
    0
}

/// `__ai` as the first argument of this program
pub fn requested() -> Option<Vec<String>> {
    let mut args = std::env::args_os().skip(1);
    if args.next()?.to_str()? != COMMAND {
        return None;
    }
    Some(args.map(|a| a.to_string_lossy().to_string()).collect())
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn segments() {
        assert_eq!(
            split_segments("a | b && c 2>&1; d $(e) 'f | g'", false),
            vec!["a ", " b ", " c 2>&1", " d ", "e) 'f | g'"]
        );
        let cmd = "curl -o /dev/null x && ls >/dev/null";
        assert_eq!(split_segments(cmd, true).concat(), cmd);
        assert_eq!(segment_program(" FOO=1 jp curl x").as_deref(), Some("curl"));
        assert_eq!(segment_program("<x> y"), None);
        assert_eq!(segment_program("./run.sh"), None);
    }

    #[test]
    fn urls_and_text() {
        assert_eq!(norm_url(" https://x/v1/chat/completions/ "), "https://x/v1");
        assert_eq!(win_path("/c/Users"), "C:/Users");
        assert_eq!(win_path("/C:/x"), "C:/x");
        assert_eq!(win_path("/home/x"), "/home/x");
        assert!(glob_match("*.lan", "nas.lan"));
        assert!(!glob_match("*.lan", "lan.com"));
        assert_eq!(error_text(r#"{"error": {"message": "bad  key\n"}}"#), "bad key");
        assert!(pwsh_quote_problem(r#"pwsh -NoProfile -Command "Get-Process""#));
        assert!(!pwsh_quote_problem("pwsh -NoProfile -Command 'Get-Process'"));
        assert_eq!(redact_line("ssh 10.0.0.1"), "ssh <IP>");
        assert_eq!(redact_line("export API_KEY=1"), "<已省略>");
        assert_eq!(parse_reply("```json\n{\"a\": 1}\n```").unwrap()["a"], 1);
    }

    #[test]
    fn history_merges_users() {
        let h = chat_history(Some(&json!([
            {"role": "assistant", "reply": "x"},
            {"role": "user", "content": "a"},
            {"role": "user", "content": "b"},
            {"role": "assistant", "reply": "ok", "commands": []},
        ])));
        assert_eq!(h.len(), 2);
        assert_eq!(h[0]["content"], "a\nb");
        assert_eq!(h[1]["role"], "assistant");
        assert_eq!(h[1]["content"], r#"{"reply": "ok", "commands": []}"#);
        let a = answer_json(&json!({"commands": [{"danger": true, "desc": "d", "cmd": "c"}], "reply": "r"}));
        assert_eq!(a, r#"{"reply": "r", "commands": [{"cmd": "c", "desc": "d", "danger": true}]}"#);
    }

    #[test]
    fn chinese_script() {
        assert!(!traditional_chinese("C 盘还剩多少空间？"));
        assert!(!traditional_chinese("哪些程序最占内存？"));
        assert!(traditional_chinese("C 槽還剩多少空間？"));
        assert!(traditional_chinese("這個資料夾裡最大的 5 個檔案"));
        assert!(lang_hint_for("这个文件夹里最大的 5 个文件", "desc").contains("简体"));
    }

    #[test]
    fn ranks_models() {
        let mut models = vec![
            json!({"id": "gpt-4o-mini"}),
            json!({"id": "gpt-5.5-2026-04-23"}),
            json!({"id": "gpt-5.5"}),
            json!({"id": "gpt-5.5-pro"}),
            json!({"id": "codex-mini"}),
        ];
        models.sort_by_cached_key(model_rank);
        let ids: Vec<String> = models.iter().map(|m| get_str(m, "id")).collect();
        assert_eq!(ids, vec!["gpt-5.5-pro", "gpt-5.5", "gpt-5.5-2026-04-23", "gpt-4o-mini", "codex-mini"]);
    }

    #[test]
    fn lua_services() {
        let re = regex::Regex::new(&format!(r"\b(\w+)\s*=\s*{LUA_STR}")).unwrap();
        let c = re.captures(r#"api_key = 'a\'b\\c'"#).unwrap();
        assert_eq!(lua_unquote(&c, 2), r"a'b\c");
    }
}
