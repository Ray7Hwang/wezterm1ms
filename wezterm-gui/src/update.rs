//! Updates from the releases of wezterm1ms on GitHub (261217); upstream's
//! checker, which looked at wezterm/wezterm, is gone.
//!
//! A thread of the GUI checks a few seconds after the start and then once a
//! day (`check_for_updates`, `check_for_updates_interval_seconds`), and
//! writes what it found to DATA_DIR/update.json. The settings (Lua) show it,
//! the sidebar puts a dot on its gear and its button in the tab bar, and a
//! notification says it once for each new version. When the check fails, it
//! tries again an hour later.
//!
//! Whether the latest release is newer is asked of GitHub: our version ends
//! with the commit it was built from, and the comparison of that commit
//! with the release's tag says which one is ahead. Following upstream rebases
//! our commits, and a release from before that is on another line than the
//! ones after it ("diverged"): then the later commit is the newer version.
//! A build of commits that are not on GitHub (built here, or by someone
//! else) is never offered one.
//!
//! The settings run `wezterm-gui __update <check|install>`, which prints one
//! line of JSON. `install` downloads the file for this system from the
//! latest release, checks it against the release's SHA256SUMS.txt, and
//! installs it next to the running version, which keeps running:
//!
//! - Windows, installed (unins000.exe next to the exe): the setup, run
//!   silently and as administrator (one UAC prompt); it renames the
//!   running exe out of the way (ci/wezterm1ms-setup.iss)
//! - Windows, the portable exe: the new exe takes the place of the running
//!   one, renamed to wezterm-gui.exe.old-<time> and removed later
//! - macOS: the new WezTerm.app takes the place of the running one, moved
//!   to .WezTerm-old-<time>.app next to it and removed later
//!
//! The new version runs once WezTerm restarts; `install --restart` asks the
//! settings to restart when all panes are idle (SESSION_DIR/restart.request).
//!
//! WEZTERM_UPDATE_API replaces https://api.github.com/repos/Ray7Hwang/wezterm1ms
//! for tests.

use crate::aicli::{http_builder, t};
use config::{configuration, wezterm_version};
use serde::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const COMMAND: &str = "__update";

const REPO_API: &str = "https://api.github.com/repos/Ray7Hwang/wezterm1ms";

/// Whether a newer version is out, for the dot on the gear
static AVAILABLE: AtomicBool = AtomicBool::new(false);

pub fn available() -> bool {
    AVAILABLE.load(Ordering::Relaxed)
}

/// What the last check found, in DATA_DIR/update.json
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// When, in seconds since 1970
    pub checked_at: u64,
    /// The version that checked
    pub current: String,
    /// The tag of the latest release, and its page
    pub latest: String,
    pub url: String,
    /// Whether the latest release is newer than `current`
    pub available: bool,
    /// Whether GitHub knows the commit of `current`: not for a build of
    /// commits of one's own, which is never offered an update
    pub known: bool,
    /// The release the notification was shown for
    pub notified: String,
}

fn state_file() -> PathBuf {
    config::DATA_DIR.join("update.json")
}

pub fn read_state() -> State {
    std::fs::read(state_file())
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default()
}

fn write_state(state: &State) {
    let file = state_file();
    if let Some(dir) = file.parent() {
        let _ = config::create_user_owned_dirs(dir);
    }
    // Another file first, then renamed: the Lua side never sees half of it
    let tmp = file.with_extension("json.tmp");
    if let Ok(data) = serde_json::to_vec_pretty(state) {
        if std::fs::write(&tmp, data).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn api_base() -> String {
    std::env::var("WEZTERM_UPDATE_API")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| REPO_API.to_string())
        .trim_end_matches('/')
        .to_string()
}

/// The commit this version was built from: the end of the version,
/// 20261216-181234-81e10d07
fn own_commit() -> Option<String> {
    let commit = wezterm_version().rsplit('-').next()?;
    (commit.len() >= 7 && commit.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| commit.to_string())
}

fn network_error(url: &str, err: impl std::fmt::Display) -> String {
    format!("{}{err} ({url})", t("Network error: ", "網路錯誤：", "网络错误："))
}

/// GET of a JSON document; None for 404
fn get_json(url: &str) -> Result<Option<Value>, String> {
    let agent = http_builder(url)
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .build();
    match agent
        .get(url)
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", &format!("wezterm1ms/{}", wezterm_version()))
        .call()
    {
        Ok(response) => {
            let text = response.into_string().map_err(|e| network_error(url, e))?;
            serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| network_error(url, e))
        }
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(ureq::Error::Status(403, _)) | Err(ureq::Error::Status(429, _)) => Err(t(
            "GitHub limits how often it is asked, try again in an hour",
            "GitHub 限制了查詢次數，一小時後再試",
            "GitHub 限制了查询次数，一小时后再试",
        )),
        Err(ureq::Error::Status(code, _)) => Err(network_error(url, format!("HTTP {code}"))),
        Err(err) => Err(network_error(url, err)),
    }
}

/// The latest release, as GitHub describes it
fn latest_release() -> Result<Value, String> {
    let url = format!("{}/releases/latest", api_base());
    get_json(&url)?.ok_or_else(|| {
        t(
            "There is no release yet",
            "還沒有發佈過版本",
            "还没有发布过版本",
        )
    })
}

/// When a commit was made, as GitHub gives it: 2026-12-22T12:26:27Z, always in
/// UTC, so that the later one is also the greater string
fn commit_date(commit: &Value) -> Option<&str> {
    commit["commit"]["committer"]["date"].as_str()
}

/// Whether the release is newer, from GitHub's comparison `ours...tag`.
/// `tag_commit` gets the commit of the tag, asked for only when needed.
fn is_newer(
    compared: &Value,
    tag_commit: impl FnOnce() -> Result<Option<Value>, String>,
) -> Result<bool, String> {
    match compared["status"].as_str() {
        // The tag has commits that this version has not, and this one none
        // that the tag has not
        Some("ahead") => Ok(true),
        // Both have: our commits were rebased between the two
        Some("diverged") => {
            let theirs = tag_commit()?;
            Ok(
                match (
                    commit_date(&compared["base_commit"]),
                    theirs.as_ref().and_then(commit_date),
                ) {
                    (Some(ours), Some(theirs)) => theirs > ours,
                    _ => false,
                },
            )
        }
        // "identical", "behind"
        _ => Ok(false),
    }
}

/// Asks GitHub whether the release is newer than this version, writes the
/// answer to update.json, and gives it with the release
fn check() -> Result<(State, Value), String> {
    let release = latest_release()?;
    let tag = release["tag_name"].as_str().unwrap_or_default().to_string();
    if tag.is_empty() {
        return Err(t(
            "GitHub's answer has no version in it",
            "GitHub 的回覆裡沒有版本號",
            "GitHub 的回复里没有版本号",
        ));
    }
    let compared = match own_commit() {
        Some(commit) => get_json(&format!("{}/compare/{commit}...{tag}", api_base()))?,
        None => None,
    };
    let known = compared.is_some();
    let available = match &compared {
        Some(compared) => is_newer(compared, || {
            get_json(&format!("{}/commits/{tag}", api_base()))
        })?,
        None => false,
    };
    let old = read_state();
    let state = State {
        checked_at: now(),
        current: wezterm_version().to_string(),
        latest: tag.clone(),
        url: release["html_url"].as_str().unwrap_or_default().to_string(),
        available,
        known,
        notified: old.notified,
    };
    write_state(&state);
    AVAILABLE.store(available, Ordering::Relaxed);
    Ok((state, release))
}

// ---------------------------------------------------------------- install

/// The file of a release that installs on this system
fn asset_name() -> Result<&'static str, String> {
    if cfg!(windows) {
        Ok(if is_installed() {
            "WezTerm-windows-x64-setup.exe"
        } else {
            "wezterm-gui.exe"
        })
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Ok("WezTerm-macos-aarch64.tar.gz")
    } else {
        Err(t(
            "There are no new versions for this system to install from here",
            "這個系統沒有可以從這裡安裝的新版本",
            "这个系统没有可以从这里安装的新版本",
        ))
    }
}

/// Installed by the setup, which leaves its uninstaller next to the exe
fn is_installed() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("unins000.exe").is_file()))
        .unwrap_or(false)
}

fn asset_url(release: &Value, name: &str) -> Option<String> {
    release["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"].as_str() == Some(name))
        .and_then(|a| a["browser_download_url"].as_str())
        .map(str::to_string)
}

fn missing_file(name: &str) -> String {
    format!(
        "{}{name}",
        t(
            "The release has no ",
            "這個版本的發佈裡沒有 ",
            "这个版本的发布里没有 "
        )
    )
}

/// The hash of a file from the release's SHA256SUMS.txt, written by
/// sha256sum: "<hex>  <name>", or "<hex> *<name>"
fn expected_sha256(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then(|| hash.to_ascii_lowercase())
    })
}

fn download_text(url: &str) -> Result<String, String> {
    let agent = http_builder(url)
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build();
    agent
        .get(url)
        .call()
        .map_err(|e| network_error(url, e))?
        .into_string()
        .map_err(|e| network_error(url, e))
}

/// Downloads to `to`, and gives the SHA-256 of what came
fn download(url: &str, to: &Path) -> Result<String, String> {
    // No limit on the whole: 130 MB take a while on a slow line; only on
    // waiting for the next bytes
    let agent = http_builder(url)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .build();
    let response = agent.get(url).call().map_err(|e| network_error(url, e))?;
    let mut reader = response.into_reader();
    let mut file = std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| network_error(url, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(|e| format!("{}: {e}", to.display()))?;
    }
    file.flush().map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Downloads the file for this system from the release, checked
fn fetch(release: &Value) -> Result<PathBuf, String> {
    let name = asset_name()?;
    let url = asset_url(release, name).ok_or_else(|| missing_file(name))?;
    let sums_url =
        asset_url(release, "SHA256SUMS.txt").ok_or_else(|| missing_file("SHA256SUMS.txt"))?;
    let sums = download_text(&sums_url)?;
    let expected = expected_sha256(&sums, name).ok_or_else(|| missing_file(name))?;

    let dir = std::env::temp_dir().join("wezterm-update");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = dir.join(name);
    let got = download(&url, &file)?;
    if got != expected {
        let _ = std::fs::remove_file(&file);
        return Err(format!(
            "{}{name}",
            t(
                "The download is damaged (its SHA-256 is not the one of the release), try again: ",
                "下載的檔案不完整（SHA-256 和發佈的對不上），再試一次：",
                "下载的文件不完整（SHA-256 和发布的对不上），再试一次："
            )
        ));
    }
    Ok(file)
}

fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

/// Puts `new` in the place of the running `exe`, which is renamed out of
/// the way (Windows lets a running exe be renamed, not replaced)
#[cfg(windows)]
fn replace_exe(exe: &Path, new: &Path) -> Result<(), String> {
    let dir = exe.parent().ok_or("no folder")?;
    let name = exe.file_name().ok_or("no name")?.to_string_lossy().to_string();
    let next = dir.join(format!("{name}.new"));
    let old = dir.join(format!("{name}.old-{}", stamp()));
    let denied = |e: std::io::Error| {
        format!(
            "{}{} ({e})",
            t("Cannot write to ", "寫不進 ", "写不进 "),
            dir.display()
        )
    };
    std::fs::copy(new, &next).map_err(denied)?;
    if let Err(e) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&next);
        return Err(denied(e));
    }
    if let Err(e) = std::fs::rename(&next, exe) {
        let _ = std::fs::rename(&old, exe);
        let _ = std::fs::remove_file(&next);
        return Err(denied(e));
    }
    Ok(())
}

/// Runs the setup as administrator (UAC asks), silently, and waits for it
#[cfg(windows)]
fn run_setup(setup: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use winapi::shared::winerror::ERROR_CANCELLED;
    use winapi::um::errhandlingapi::GetLastError;
    use winapi::um::handleapi::CloseHandle;
    use winapi::um::processthreadsapi::GetExitCodeProcess;
    use winapi::um::shellapi::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use winapi::um::synchapi::WaitForSingleObject;
    use winapi::um::winbase::INFINITE;
    use winapi::um::winuser::SW_SHOWNORMAL;

    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let log = setup.with_extension("log");
    // /SILENT: only its progress; the tasks chosen last time stay
    let params = format!(
        "/SILENT /SUPPRESSMSGBOXES /NORESTART /SP- \"/LOG={}\"",
        log.display()
    );
    let verb = wide("runas".as_ref());
    let file = wide(setup.as_os_str());
    let params = wide(params.as_ref());
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = SW_SHOWNORMAL;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let err = unsafe { GetLastError() };
        return Err(if err == ERROR_CANCELLED {
            t(
                "Not updated: the administrator prompt was cancelled",
                "沒有更新：管理員確認被取消了",
                "没有更新：管理员确认被取消了",
            )
        } else {
            format!("{}{}", t("The setup did not start: ", "安裝程式沒有啟動：", "安装程序没有启动："),
                std::io::Error::from_raw_os_error(err as i32))
        });
    }
    if info.hProcess.is_null() {
        return Ok(());
    }
    let mut code = 0u32;
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
    }
    if code != 0 {
        return Err(format!(
            "{}{code} ({})",
            t("The setup failed, code ", "安裝程式失敗，代碼 ", "安装程序失败，代码 "),
            log.display()
        ));
    }
    Ok(())
}

/// The WezTerm.app the running program is in
#[cfg(target_os = "macos")]
fn app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .find(|p| p.extension().map_or(false, |e| e == "app"))
        .map(Path::to_path_buf)
}

/// Unpacks the WezTerm.app of the download beside the running one, and
/// swaps the two
#[cfg(target_os = "macos")]
fn replace_app(archive: &Path) -> Result<(), String> {
    let app = app_bundle().ok_or_else(|| {
        t(
            "This WezTerm is not in an app (WezTerm.app), so it can't update itself",
            "這個 WezTerm 不在應用程式（WezTerm.app）裡，沒法自己更新",
            "这个 WezTerm 不在应用程序（WezTerm.app）里，没法自己更新",
        )
    })?;
    let parent = app.parent().ok_or("no folder")?.to_path_buf();
    let denied = |e: std::io::Error| {
        format!(
            "{}{} ({e})",
            t("Cannot write to ", "寫不進 ", "写不进 "),
            parent.display()
        )
    };
    // In the same folder, so that the swap is two renames
    let staging = parent.join(format!(".WezTerm-update-{}", stamp()));
    std::fs::create_dir(&staging).map_err(denied)?;
    let unpacked = (|| -> Result<PathBuf, String> {
        let file = std::fs::File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
        tar.set_preserve_permissions(true);
        tar.unpack(&staging)
            .map_err(|e| format!("{}: {e}", archive.display()))?;
        let new = staging.join("WezTerm.app");
        if !new.join("Contents/MacOS/wezterm-gui").is_file() {
            return Err(missing_file("WezTerm.app/Contents/MacOS/wezterm-gui"));
        }
        Ok(new)
    })();
    let new = match unpacked {
        Ok(new) => new,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
    };
    let old = parent.join(format!(".WezTerm-old-{}.app", stamp()));
    if let Err(e) = std::fs::rename(&app, &old) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(denied(e));
    }
    if let Err(e) = std::fs::rename(&new, &app) {
        let _ = std::fs::rename(&old, &app);
        let _ = std::fs::remove_dir_all(&staging);
        return Err(denied(e));
    }
    let _ = std::fs::remove_dir_all(&staging);
    Ok(())
}

fn install_file(file: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        if is_installed() {
            return run_setup(file);
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        return replace_exe(&exe, file);
    }
    #[cfg(target_os = "macos")]
    {
        return replace_app(file);
    }
    #[allow(unreachable_code)]
    {
        let _ = file;
        Err(asset_name().err().unwrap_or_default())
    }
}

/// What earlier updates left: the exe or the app they replaced, once it no
/// longer runs
fn remove_leftovers() {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(_) => return,
    };
    #[cfg(target_os = "macos")]
    let (dir, prefix) = match app_bundle().and_then(|a| a.parent().map(Path::to_path_buf)) {
        Some(dir) => (dir, ".WezTerm-old-".to_string()),
        None => return,
    };
    #[cfg(not(target_os = "macos"))]
    let (dir, prefix) = match (exe.parent(), exe.file_name()) {
        (Some(dir), Some(name)) => (dir.to_path_buf(), format!("{}.old-", name.to_string_lossy())),
        _ => return,
    };
    let _ = &exe;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(&prefix) {
                let path = entry.path();
                // A file still running stays, Windows won't remove it
                let _ = if path.is_dir() {
                    std::fs::remove_dir_all(&path)
                } else {
                    std::fs::remove_file(&path)
                };
            }
        }
    }
}

/// The settings restart WezTerm once all panes are idle when this file is
/// there (the Lua config, session.tick)
fn request_restart() {
    let dir = std::env::var_os("WEZTERM_SESSION_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| config::HOME_DIR.join(".wezterm-session"));
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("restart.request"), b"update\n");
}

fn install(restart: bool) -> Result<Value, String> {
    let (state, release) = check()?;
    if !state.available {
        return Err(t(
            "This is the latest version",
            "已經是最新版本",
            "已经是最新版本",
        ));
    }
    let file = fetch(&release)?;
    let result = install_file(&file);
    let _ = std::fs::remove_file(&file);
    result?;
    if restart {
        request_restart();
    }
    Ok(json!({"ok": true, "installed": state.latest, "url": state.url}))
}

// ---------------------------------------------------------------- command

pub fn requested() -> Option<Vec<String>> {
    let mut args = std::env::args_os().skip(1);
    if args.next()?.to_str()? != COMMAND {
        return None;
    }
    Some(args.map(|a| a.to_string_lossy().to_string()).collect())
}

pub fn run(args: Vec<String>) -> i32 {
    crate::aicli::set_language();
    let mode = args.first().cloned().unwrap_or_default();
    let result = match mode.as_str() {
        "check" => check().map(|(state, _)| {
            let mut v = serde_json::to_value(&state).unwrap_or_default();
            v["ok"] = json!(true);
            v
        }),
        "install" => install(args.iter().any(|a| a == "--restart")),
        _ => Err(format!("usage: wezterm-gui {COMMAND} <check|install [--restart]>")),
    };
    let (out, code) = match result {
        Ok(v) => (v, 0),
        Err(error) => (json!({"ok": false, "error": error}), 1),
    };
    println!("{out}");
    code
}

// ---------------------------------------------------------------- the GUI

/// The dot from the last check, before this one checks again
pub fn load_last_state() {
    let state = read_state();
    AVAILABLE.store(
        state.available && state.current == wezterm_version(),
        Ordering::Relaxed,
    );
}

/// How long after a check that failed (no network) the next one is
const RETRY: Duration = Duration::from_secs(3600);

fn update_checker() {
    remove_leftovers();
    let interval = Duration::from_secs(
        configuration()
            .check_for_updates_interval_seconds
            .max(3600),
    );
    // Soon after the start when the last check is older than the interval,
    // else when it will be
    let last = read_state();
    let since = Duration::from_secs(now().saturating_sub(last.checked_at));
    let first = if last.current == wezterm_version() {
        interval.saturating_sub(since).max(Duration::from_secs(10))
    } else {
        Duration::from_secs(10)
    };
    std::thread::sleep(first);

    let my_sock = config::RUNTIME_DIR.join(format!("gui-sock-{}", unsafe { libc::getpid() }));
    loop {
        let mut wait = interval;
        if configuration().check_for_updates {
            match check() {
                Ok((mut state, _)) => {
                    // One notification for each version, by the first of the
                    // GUI processes running
                    let socks = wezterm_client::discovery::discover_gui_socks();
                    if state.available
                        && state.notified != state.latest
                        && (socks.is_empty() || socks[0] == my_sock)
                    {
                        wezterm_toast_notification::persistent_toast_notification(
                            &format!("WezTerm {}", state.latest),
                            config::t!(
                                "A new version is out: Settings, Update",
                                "有新版本了：在設定裡按“更新”",
                                "有新版本了：在设置里点“更新”"
                            ),
                        );
                        state.notified = state.latest.clone();
                        write_state(&state);
                    }
                }
                Err(err) => {
                    log::info!("checking for updates: {err}");
                    wait = interval.min(RETRY);
                }
            }
        }
        std::thread::sleep(wait);
    }
}

pub fn start_update_checker() {
    static CHECKER_STARTED: AtomicBool = AtomicBool::new(false);
    if let Ok(false) =
        CHECKER_STARTED.compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
    {
        std::thread::Builder::new()
            .name("update_checker".into())
            .spawn(update_checker)
            .expect("failed to spawn update checker thread");
    }
}

#[cfg(test)]
mod test {
    use super::{expected_sha256, is_newer};
    use serde_json::{json, Value};

    fn commit(date: &str) -> Value {
        json!({"commit": {"committer": {"date": date}}})
    }

    #[test]
    fn newer() {
        let ours = "2026-12-19T09:52:16Z";
        let compared = |status: &str| json!({"status": status, "base_commit": commit(ours)});
        let unasked = || -> Result<Option<Value>, String> { panic!("no need to ask") };
        assert_eq!(is_newer(&compared("ahead"), unasked), Ok(true));
        assert_eq!(is_newer(&compared("identical"), unasked), Ok(false));
        assert_eq!(is_newer(&compared("behind"), unasked), Ok(false));

        // Rebased on upstream between the two releases
        let later = || Ok(Some(commit("2026-12-22T12:26:27Z")));
        assert_eq!(is_newer(&compared("diverged"), later), Ok(true));
        // A build of a branch, made after the release
        let earlier = || Ok(Some(commit("2026-12-18T10:00:00Z")));
        assert_eq!(is_newer(&compared("diverged"), earlier), Ok(false));
        assert_eq!(is_newer(&compared("diverged"), || Ok(None)), Ok(false));
        assert!(is_newer(&compared("diverged"), || Err("offline".to_string())).is_err());
    }

    #[test]
    fn sums() {
        let sums = "AB12  WezTerm-windows-x64-setup.exe\ncd34 *wezterm-gui.exe\n";
        assert_eq!(
            expected_sha256(sums, "WezTerm-windows-x64-setup.exe").as_deref(),
            Some("ab12")
        );
        assert_eq!(expected_sha256(sums, "wezterm-gui.exe").as_deref(), Some("cd34"));
        assert_eq!(expected_sha256(sums, "SHA256SUMS.txt"), None);
    }
}
