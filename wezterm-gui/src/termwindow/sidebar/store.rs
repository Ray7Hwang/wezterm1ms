//! The sidebar's own data: the commands (`snippets.json`) and the hosts
//! (`hosts.json`) in `file_sidebar_data_dir`. One copy for the process,
//! so that all windows show the same; it is read again when a file
//! changes on disk (the Lua config's command palette reads the same
//! commands, and the files may be edited by hand), at most once a second.
//! A change is written to a temporary file that then takes the place of
//! the old one, which is kept as `*.bak`.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime};

#[derive(Debug, Clone, Default, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SnippetGroup {
    pub name: String,
    /// The environments it is for, as in the command palette: `linux`,
    /// `gitbash`, `pwsh`, `macos`; none is for all
    #[serde(default)]
    pub env: Vec<String>,
}

#[derive(Debug, Clone, Default, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Snippet {
    pub id: String,
    pub name: String,
    pub group: String,
    pub cmd: String,
    /// The command palette presses Enter after it
    #[serde(default)]
    pub run: bool,
}

#[derive(Debug, Clone, Default, Hash, Serialize, Deserialize)]
pub(super) struct SnippetFile {
    #[serde(default = "one")]
    pub version: u32,
    #[serde(default)]
    pub groups: Vec<SnippetGroup>,
    #[serde(default)]
    pub snippets: Vec<Snippet>,
}

#[derive(Debug, Clone, Default, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Host {
    pub id: String,
    pub name: String,
    pub group: String,
    pub address: String,
    #[serde(default = "ssh_port")]
    pub port: u16,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub password: String,
    /// Relative to the data directory, or absolute
    #[serde(default)]
    pub key_file: String,
    #[serde(default)]
    pub key_passphrase: String,
    /// debian, ubuntu, osx, windows, alpine, or empty
    #[serde(default)]
    pub os: String,
    /// Local forwards, as ssh's -L takes them: `[bind:]port:host:hostport`
    #[serde(default)]
    pub forwards: Vec<String>,
}

#[derive(Debug, Clone, Default, Hash, Serialize, Deserialize)]
pub(super) struct HostFile {
    #[serde(default = "one")]
    pub version: u32,
    /// The order of the groups; those only in hosts come after
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub hosts: Vec<Host>,
}

fn one() -> u32 {
    1
}

fn ssh_port() -> u16 {
    22
}

struct Loaded<T> {
    data: T,
    /// It was read at least once
    loaded: bool,
    modified: Option<SystemTime>,
    error: Option<String>,
}

impl<T: Default> Default for Loaded<T> {
    fn default() -> Self {
        Self {
            data: T::default(),
            loaded: false,
            modified: None,
            error: None,
        }
    }
}

#[derive(Default)]
struct Store {
    dir: Option<PathBuf>,
    /// The starter library differs between languages
    language: config::UiLanguage,
    snippets: Loaded<SnippetFile>,
    hosts: Loaded<HostFile>,
    checked: Option<Instant>,
    /// Goes up with every change, read or written, for the views' hashes
    generation: u64,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

pub(super) const SNIPPETS: &str = "snippets.json";
pub(super) const HOSTS: &str = "hosts.json";

/// The data directory of the config
pub(super) fn data_dir(config: &config::ConfigHandle) -> PathBuf {
    match &config.file_sidebar_data_dir {
        Some(dir) if !dir.trim().is_empty() => {
            let dir = dir.trim();
            match dir.strip_prefix("~/").or_else(|| dir.strip_prefix("~\\")) {
                Some(rest) => config::HOME_DIR.join(rest),
                None => PathBuf::from(dir),
            }
        }
        _ => config::HOME_DIR.join(".wezterm-sidebar"),
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Reads a file again if it changed. `starter` is what to show while the
/// file doesn't exist: the commands that come with the program (261204),
/// written to the file with the first change
fn load<T: Default + for<'de> Deserialize<'de>>(
    path: &Path,
    into: &mut Loaded<T>,
    starter: Option<&str>,
) -> bool {
    let now = modified(path);
    if into.loaded && now == into.modified {
        return false;
    }
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<T>(&text) {
            Ok(data) => {
                into.data = data;
                into.error = None;
            }
            Err(err) => {
                // Keep what was read before: a file half written by hand
                // must not empty the view, nor be saved over
                into.error = Some(config::tf!("{} is not valid: {err}", "{} 格式不對：{err}", "{} 格式不对：{err}", path.display()));
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            into.data = starter
                .and_then(|text| serde_json::from_str::<T>(text).ok())
                .unwrap_or_default();
            into.error = None;
        }
        Err(err) => into.error = Some(config::tf!("Cannot read {}: {err}", "讀不了 {}：{err}", "读不了 {}：{err}", path.display())),
    }
    into.loaded = true;
    into.modified = now;
    true
}

/// Why nothing can be changed while a file can't be read
fn fix_first(err: &str) -> anyhow::Error {
    anyhow::Error::msg(config::tf!(
        "{err}. Repair the file first",
        "{err}；先修好檔案再改",
        "{err}；先修好文件再改"
    ))
}

/// Runs `f` with the store, read again first if the directory or a file
/// changed
fn with<R>(config: &config::ConfigHandle, f: impl FnOnce(&mut Store) -> R) -> R {
    let mut guard = STORE.lock().unwrap();
    let store = guard.get_or_insert_with(Store::default);
    let dir = data_dir(config);
    if store.dir.as_ref() != Some(&dir) || store.language != config.ui_language {
        *store = Store {
            dir: Some(dir.clone()),
            language: config.ui_language,
            generation: store.generation + 1,
            ..Store::default()
        };
    }
    let due = match store.checked {
        Some(at) => at.elapsed().as_millis() >= 1000,
        None => true,
    };
    if due {
        store.checked = Some(Instant::now());
        let a = load(
            &dir.join(SNIPPETS),
            &mut store.snippets,
            Some(config::builtin::starter_snippets(config.ui_language)),
        );
        let b = load(&dir.join(HOSTS), &mut store.hosts, None);
        if a || b {
            store.generation += 1;
        }
    }
    f(store)
}

/// The commands, and what went wrong reading them
pub(super) fn snippets(config: &config::ConfigHandle) -> (SnippetFile, Option<String>) {
    with(config, |s| (s.snippets.data.clone(), s.snippets.error.clone()))
}

pub(super) fn hosts(config: &config::ConfigHandle) -> (HostFile, Option<String>) {
    with(config, |s| (s.hosts.data.clone(), s.hosts.error.clone()))
}

/// Writes `text` to `path` through a temporary file, keeping the old one
/// as `*.bak`
fn write_file(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    if path.exists() {
        let bak = path.with_extension("json.bak");
        let _ = std::fs::copy(path, &bak);
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Changes the commands and writes them; not when the file couldn't be
/// read, so that what is in it isn't lost
pub(super) fn update_snippets(
    config: &config::ConfigHandle,
    f: impl FnOnce(&mut SnippetFile),
) -> anyhow::Result<()> {
    with(config, |s| {
        if let Some(err) = &s.snippets.error {
            return Err(fix_first(err));
        }
        let mut data = s.snippets.data.clone();
        f(&mut data);
        // A group nobody is in any more goes away
        let snippets = &data.snippets;
        data.groups
            .retain(|g| snippets.iter().any(|x| x.group == g.name));
        let path = s.dir.clone().unwrap_or_default().join(SNIPPETS);
        write_file(&path, &(serde_json::to_string_pretty(&data)? + "\n"))?;
        s.snippets.data = data;
        s.snippets.modified = modified(&path);
        s.generation += 1;
        Ok(())
    })
}

pub(super) fn update_hosts(
    config: &config::ConfigHandle,
    f: impl FnOnce(&mut HostFile),
) -> anyhow::Result<()> {
    with(config, |s| {
        if let Some(err) = &s.hosts.error {
            return Err(fix_first(err));
        }
        let mut data = s.hosts.data.clone();
        f(&mut data);
        let path = s.dir.clone().unwrap_or_default().join(HOSTS);
        write_file(&path, &(serde_json::to_string_pretty(&data)? + "\n"))?;
        s.hosts.data = data;
        s.hosts.modified = modified(&path);
        s.generation += 1;
        Ok(())
    })
}

/// A new id: the time in microseconds and a counter, in hex
pub(super) fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let micros = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0);
    format!(
        "{:x}{:02x}",
        micros,
        COUNTER.fetch_add(1, Ordering::Relaxed) & 0xff
    )
}

impl HostFile {
    /// The groups in order: those listed, then the others as they come
    pub fn group_order(&self) -> Vec<String> {
        let mut order: Vec<String> = self
            .groups
            .iter()
            .filter(|g| self.hosts.iter().any(|h| &h.group == *g))
            .cloned()
            .collect();
        for h in &self.hosts {
            if !order.contains(&h.group) {
                order.push(h.group.clone());
            }
        }
        order
    }
}

impl SnippetFile {
    pub fn group_order(&self) -> Vec<SnippetGroup> {
        let mut order: Vec<SnippetGroup> = self
            .groups
            .iter()
            .filter(|g| self.snippets.iter().any(|s| s.group == g.name))
            .cloned()
            .collect();
        for s in &self.snippets {
            if !order.iter().any(|g| g.name == s.group) {
                order.push(SnippetGroup {
                    name: s.group.clone(),
                    env: vec![],
                });
            }
        }
        order
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn reads_the_import() {
        let text = r#"{"version":1,"groups":[{"name":"基礎Debian","env":["linux"]}],
            "snippets":[{"id":"a","name":"磁碟","group":"基礎Debian","cmd":"df -h","run":true},
                        {"id":"b","name":"x","group":"新組","cmd":"ls"}]}"#;
        let f: SnippetFile = serde_json::from_str(text).unwrap();
        let groups = f.group_order();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].env, vec!["linux".to_string()]);
        assert!(groups[1].env.is_empty());
        let h: HostFile = serde_json::from_str(
            r#"{"groups":["VPS"],"hosts":[{"id":"1","name":"a","group":"本地","address":"1.2.3.4"}]}"#,
        )
        .unwrap();
        assert_eq!(h.hosts[0].port, 22);
        assert_eq!(h.group_order(), vec!["本地".to_string()]);
    }

    #[test]
    fn ids_differ() {
        assert_ne!(new_id(), new_id());
    }
}
