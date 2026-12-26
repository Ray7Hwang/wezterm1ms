//! Updates from the releases of wezterm1ms on GitHub (261217); upstream's
//! checker, which looked at wezterm/wezterm, is gone.
//!
//! A thread of the GUI does all of it, one step after the other (261226):
//! it checks, and when a newer version is out it downloads and installs it,
//! and has WezTerm restart once all panes are idle. It starts by itself a few
//! seconds after the start and then once a day (`check_for_updates`, which
//! the settings' "Update automatically" sets, and
//! `check_for_updates_interval_seconds`); without a network it tries again an
//! hour later. With that switch off it only starts when "Check for updates"
//! is clicked, and does the same then. `status` says where it is, for the
//! settings (Lua, `wezterm.gui.update_status`) and the dot on the gear.
//!
//! Whether the latest release is newer is asked of GitHub: our version ends
//! with the commit it was built from, and the comparison of that commit
//! with the release's tag says which one is ahead. Following upstream rebases
//! our commits, and a release from before that is on another line than the
//! ones after it ("diverged"): then the later commit is the newer version.
//! A build of commits that are not on GitHub (built here, or by someone
//! else) is never offered one.
//!
//! The thread runs `wezterm-gui __update install`, which goes on when WezTerm
//! is closed meanwhile, and prints one line of JSON; `check` only checks. Only
//! one of them installs at a time (DATA_DIR/update.lock). It downloads the file
//! for this system from the latest release, checks it against the release's
//! SHA256SUMS.txt, and installs it next to the running version, which keeps
//! running:
//!
//! - Windows, installed (unins000.exe next to the exe): the setup, run
//!   silently and as administrator (one UAC prompt); it renames the
//!   running exe out of the way (ci/wezterm1ms-setup.iss)
//! - Windows, the portable exe: the new exe takes the place of the running
//!   one, renamed to wezterm-gui.exe.old-<time> and removed later
//! - macOS: the new WezTerm.app takes the place of the running one, moved
//!   to .WezTerm-old-<time>.app next to it and removed later
//!
//! The new version runs once WezTerm restarts: the settings do that when all
//! panes are idle and SESSION_DIR/restart.request is there. DATA_DIR/update.json
//! keeps what the last check found, to look at when something is wrong.
//!
//! WEZTERM_UPDATE_API replaces https://api.github.com/repos/Ray7Hwang/wezterm1ms
//! for tests.

use crate::aicli::{http_builder, t};
use crate::termwindow::TermWindowNotif;
use ::window::WindowOps;
use config::{configuration, wezterm_version};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const COMMAND: &str = "__update";

const REPO_API: &str = "https://api.github.com/repos/Ray7Hwang/wezterm1ms";

/// Where the update is
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Not checked yet
    #[default]
    Idle,
    Checking,
    /// This is the latest version
    Latest,
    /// This build is not one of the releases
    Unknown,
    Installing,
    /// Runs once WezTerm restarts
    Installed,
    Failed,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Checking => "checking",
            Self::Latest => "latest",
            Self::Unknown => "unknown",
            Self::Installing => "installing",
            Self::Installed => "installed",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Status {
    pub phase: Phase,
    /// The tag of the newer release and its page; empty when there is none
    pub version: String,
    pub url: String,
    /// Why it failed
    pub error: String,
}

static STATUS: Mutex<Option<Status>> = Mutex::new(None);

pub fn status() -> Status {
    STATUS.lock().unwrap().clone().unwrap_or_default()
}

fn set_status(status: Status) {
    *STATUS.lock().unwrap() = Some(status);
    windows_show_status();
}

/// Has the windows show where the update is. It also has the Lua config look
/// for restart.request, which it otherwise does only when something happens
/// in a window.
fn windows_show_status() {
    promise::spawn::spawn_into_main_thread(async move {
        if let Some(front_end) = crate::frontend::try_front_end() {
            for win in front_end.gui_windows() {
                win.window
                    .notify(TermWindowNotif::Apply(Box::new(|term_window| {
                        term_window.update_status_changed();
                    })));
            }
        }
    })
    .detach();
}

/// Whether a newer version is out, for the dot on the gear
pub fn available() -> bool {
    !status().version.is_empty()
}

/// What the last check found, in DATA_DIR/update.json
#[derive(Debug, Default, Clone, Serialize)]
struct State {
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
}

fn state_file() -> PathBuf {
    config::DATA_DIR.join("update.json")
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

/// The error of a request, for the settings: ureq puts the whole address in
/// front, of which the host is enough
fn network_error(url: &str, err: impl std::fmt::Display) -> String {
    let err = err.to_string();
    let reason = err.strip_prefix(url).unwrap_or(&err);
    let reason = reason.trim_start_matches([':', ' ']);
    let host = url.split('/').nth(2).unwrap_or(url);
    let error = t("Network error: ", "網路錯誤：", "网络错误：");
    format!("{error}{reason} ({host})")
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
    let state = State {
        checked_at: now(),
        current: wezterm_version().to_string(),
        latest: tag.clone(),
        url: release["html_url"].as_str().unwrap_or_default().to_string(),
        available,
        known,
    };
    write_state(&state);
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

/// The Lua config restarts WezTerm once all panes are idle when this file is
/// there (session.tick)
fn request_restart() {
    let dir = std::env::var_os("WEZTERM_SESSION_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| config::HOME_DIR.join(".wezterm-session"));
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("restart.request"), b"update\n");
}

/// Why nothing was installed
struct Failure {
    error: String,
    /// It did not come as far as installing: worth another try soon
    download: bool,
}

/// Installs the latest release, unless the version on the disk is that one
fn install() -> Result<Value, Failure> {
    let failed = |download: bool| move |error: String| Failure { error, download };
    // Connections to GitHub break now and then: not worth waiting an hour
    let mut tries = 1;
    let (state, file) = loop {
        let got = check().and_then(|(state, release)| {
            let file = state.available.then(|| fetch(&release)).transpose()?;
            Ok((state, file))
        });
        match got {
            Ok(got) => break got,
            Err(_) if tries < 3 => {
                std::thread::sleep(Duration::from_secs(5));
                tries += 1;
            }
            Err(error) => return Err(failed(true)(error)),
        }
    };
    if let Some(file) = file {
        let result = install_file(&file);
        let _ = std::fs::remove_file(&file);
        result.map_err(failed(false))?;
    }
    Ok(json!({"ok": true, "updated": state.available, "latest": state.latest}))
}

/// `wezterm-gui __update install` with this exe: when another WezTerm has
/// installed a new version meanwhile, that one runs, and finds nothing to do
fn install_command() -> std::io::Result<std::process::Command> {
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    cmd.args([COMMAND, "install"])
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(winapi::um::winbase::CREATE_NO_WINDOW);
    }
    Ok(cmd)
}

/// Installs when no other WezTerm is at it; else waits for that one, and
/// starts over with what is on the disk then. Gives the line to print.
fn install_alone() -> Value {
    let failed = |f: Failure| json!({"ok": false, "error": f.error, "download": f.download});
    let path = config::DATA_DIR.join("update.lock");
    let _ = config::create_user_owned_dirs(&config::DATA_DIR);
    let lock = match std::fs::File::create(&path) {
        Ok(lock) => lock,
        Err(e) => {
            return failed(Failure {
                error: format!("{}: {e}", path.display()),
                download: false,
            })
        }
    };
    if lock.try_lock().is_ok() {
        return install().unwrap_or_else(failed);
    }
    let _ = lock.lock();
    drop(lock);
    run_install_command().unwrap_or_else(failed)
}

/// Runs install_command, and gives the line it printed
fn run_install_command() -> Result<Value, Failure> {
    let failed = |error: String| Failure {
        error,
        download: false,
    };
    let output = install_command()
        .and_then(|mut cmd| cmd.output())
        .map_err(|e| failed(e.to_string()))?;
    let answer: Value = serde_json::from_slice(&output.stdout).map_err(|e| {
        let err = String::from_utf8_lossy(&output.stderr);
        failed(format!("{e} {}", err.trim()))
    })?;
    if answer["ok"].as_bool() == Some(true) {
        Ok(answer)
    } else {
        Err(Failure {
            error: answer["error"].as_str().unwrap_or_default().to_string(),
            download: answer["download"].as_bool().unwrap_or(false),
        })
    }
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
        "install" => Ok(install_alone()),
        _ => Err(format!("usage: wezterm-gui {COMMAND} <check|install>")),
    };
    let out = result.unwrap_or_else(|error| json!({"ok": false, "error": error}));
    println!("{out}");
    if out["ok"].as_bool() == Some(true) {
        0
    } else {
        1
    }
}

// ---------------------------------------------------------------- the GUI

/// How long after a check that failed (no network) the next one is
const RETRY: Duration = Duration::from_secs(3600);

/// An update that nobody asked for restarts WezTerm when nothing was typed
/// for this long, so that it doesn't come in the middle of a command
const QUIET: Duration = Duration::from_secs(30);

/// Asks the thread to update now; whether it was asked for by hand
static ASK: Mutex<Option<Sender<bool>>> = Mutex::new(None);

/// Checks, and installs what is newer. `by_hand`: the user waits for it, it
/// restarts as soon as all panes are idle. Nothing when it is at it already,
/// or done but for the restart.
pub fn start(by_hand: bool) {
    let mut status = STATUS.lock().unwrap();
    let phase = status.as_ref().map(|s| s.phase).unwrap_or_default();
    if matches!(
        phase,
        Phase::Checking | Phase::Installing | Phase::Installed
    ) {
        return;
    }
    let asked = ASK
        .lock()
        .unwrap()
        .as_ref()
        .map_or(false, |ask| ask.send(by_hand).is_ok());
    if asked {
        *status = Some(Status {
            phase: Phase::Checking,
            ..Default::default()
        });
    }
}

fn interval() -> Duration {
    Duration::from_secs(
        configuration()
            .check_for_updates_interval_seconds
            .max(3600),
    )
}

/// Returns once nothing was typed for QUIET
fn wait_until_quiet() {
    let quiet = chrono::Duration::from_std(QUIET).unwrap();
    while let Some(mux) = mux::Mux::try_get() {
        let last = mux.iter_clients().iter().map(|c| c.last_input).max();
        if last.map_or(true, |last| chrono::Utc::now() - last >= quiet) {
            return;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// All of it, once. Gives how long to wait for the next time.
fn update(by_hand: bool) -> Duration {
    crate::aicli::set_language();
    let before = status();
    // While one waits for the restart, that stays what the settings show
    let waiting = before.phase == Phase::Installed;
    if !waiting {
        set_status(Status {
            phase: Phase::Checking,
            ..Default::default()
        });
    }
    let state = match check() {
        Ok((state, _)) => state,
        Err(error) => {
            log::info!("checking for updates: {error}");
            if by_hand {
                set_status(Status {
                    phase: Phase::Failed,
                    error,
                    ..Default::default()
                });
            } else if !waiting {
                set_status(Status::default());
            }
            return interval().min(RETRY);
        }
    };
    if !state.available {
        set_status(Status {
            phase: if state.known {
                Phase::Latest
            } else {
                Phase::Unknown
            },
            ..Default::default()
        });
        return interval();
    }
    if waiting && before.version == state.latest {
        return interval();
    }

    let mut status = Status {
        phase: Phase::Installing,
        version: state.latest,
        url: state.url,
        error: String::new(),
    };
    set_status(status.clone());
    if let Err(failure) = run_install_command() {
        log::error!("updating to {}: {}", status.version, failure.error);
        status.phase = Phase::Failed;
        status.error = failure.error;
        set_status(status);
        return if failure.download {
            interval().min(RETRY)
        } else {
            interval()
        };
    }
    status.phase = Phase::Installed;
    set_status(status);
    if !by_hand {
        wait_until_quiet();
    }
    request_restart();
    windows_show_status();
    interval()
}

fn update_thread(asked: std::sync::mpsc::Receiver<bool>) {
    remove_leftovers();
    let mut wait = Duration::from_secs(10);
    loop {
        let by_hand = match asked.recv_timeout(wait) {
            Ok(by_hand) => by_hand,
            Err(RecvTimeoutError::Timeout) if configuration().check_for_updates => false,
            Err(RecvTimeoutError::Timeout) => {
                wait = interval();
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        wait = update(by_hand);
    }
}

pub fn start_update_thread() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !STARTED.swap(true, Ordering::Relaxed) {
        let (ask, asked) = channel();
        *ASK.lock().unwrap() = Some(ask);
        std::thread::Builder::new()
            .name("updates".into())
            .spawn(move || update_thread(asked))
            .expect("failed to spawn the update thread");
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
