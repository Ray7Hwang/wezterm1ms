//! What comes inside the program so that it works the first time it is
//! opened, before anyone has written a configuration (261204):
//!
//! * `wezterm_default.lua`, the configuration used when there is no
//!   `wezterm.lua` anywhere. A configuration of one's own can start from it
//!   with `local config = require 'wezterm_default'` and change a few things.
//! * `wezterm_user.lua`, such a configuration of one's own, written to
//!   `~/.wezterm.lua` by the GUI the first time it starts and finds no
//!   wezterm.lua (261214); the font size is set there.
//! * helper files the configuration and the sidebar run: the AI backend
//!   `snip_ai.py` with empty defaults for user-provided AI settings
//!   (`ai_defaults.json`), and a starter library of commands. They are written out to
//!   `DATA_DIR/builtin/` when first asked for, and again when the program
//!   carries a different copy (after an update).
//! * small questions about the machine the Lua configuration can't answer by
//!   itself without starting a process: where a working Python 3 is, and
//!   which build of Windows this is.
use crate::UiLanguage;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use wezterm_dynamic::ToDynamic;

/// The name to `require` the built-in configuration by
pub const DEFAULT_CONFIG_MODULE: &str = "wezterm_default";

/// The source of the built-in configuration
pub const DEFAULT_CONFIG: &str = include_str!("builtin/wezterm_default.lua");

/// The `~/.wezterm.lua` written the first time the program is opened
/// (261214): it loads the built-in configuration and sets the font size,
/// on the line the settings page changes as well
pub const USER_CONFIG: &str = include_str!("builtin/wezterm_user.lua");

/// Writes `USER_CONFIG` to `~/.wezterm.lua` when there is no wezterm.lua
/// anywhere the program looks, so that from the first start on there is a
/// file of one's own to change. Not when a configuration file was named
/// (`--config-file`, `WEZTERM_CONFIG_FILE`) or skipped (`-n`). Returns the
/// path written.
pub fn write_first_config(named_or_skipped: bool) -> Option<PathBuf> {
    if named_or_skipped || std::env::var_os("WEZTERM_CONFIG_FILE").is_some() {
        return None;
    }
    if crate::config::config_file_candidates()
        .iter()
        .any(|p| p.path.exists())
    {
        return None;
    }
    let path = crate::HOME_DIR.join(".wezterm.lua");
    let written = (|| -> std::io::Result<()> {
        use std::io::Write;
        // create_new: never over a file that turned up in the meantime
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        if let Err(err) = file.write_all(USER_CONFIG.as_bytes()) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(err);
        }
        Ok(())
    })();
    match written {
        Ok(()) => {
            log::info!("wrote the first configuration to {}", path.display());
            Some(path)
        }
        Err(err) => {
            // The built-in configuration is used then, as before
            log::warn!("could not write {}: {err:#}", path.display());
            None
        }
    }
}

/// The helper files: (name, contents)
const FILES: &[(&str, &str)] = &[
    ("snip_ai.py", include_str!("builtin/snip_ai.py")),
    ("snippets.en.json", include_str!("builtin/snippets.en.json")),
    ("snippets.zh-TW.json", include_str!("builtin/snippets.zh-TW.json")),
    ("snippets.zh-CN.json", include_str!("builtin/snippets.zh-CN.json")),
    ("ai_defaults.json", include_str!("builtin/ai_defaults.json")),
];

/// Files written out along with another one, which reads them from its
/// own directory: (file, what goes with it)
const COMPANIONS: &[(&str, &str)] = &[("snip_ai.py", "ai_defaults.json")];

/// Where the helper files are written out
pub fn builtin_dir() -> PathBuf {
    crate::DATA_DIR.join("builtin")
}

/// The contents of a helper file, if there is one by that name
pub fn builtin_file_contents(name: &str) -> Option<&'static str> {
    FILES.iter().find(|(n, _)| *n == name).map(|(_, text)| *text)
}

/// The starter library of commands in a language
pub fn starter_snippets(lang: UiLanguage) -> &'static str {
    builtin_file_contents(&format!("snippets.{}.json", lang.tag())).unwrap_or("")
}

/// The path of a helper file, written out first if it isn't there or
/// differs from the copy inside the program; the files that go with it
/// as well
pub fn builtin_file(name: &str) -> anyhow::Result<PathBuf> {
    let path = write_out(name)?;
    for (file, companion) in COMPANIONS {
        if *file == name {
            write_out(companion)?;
        }
    }
    Ok(path)
}

fn write_out(name: &str) -> anyhow::Result<PathBuf> {
    let text = builtin_file_contents(name)
        .ok_or_else(|| anyhow::anyhow!("no built-in file named {name}"))?;
    let dir = builtin_dir();
    let path = dir.join(name);
    let same = std::fs::read(&path)
        .map(|have| have == text.as_bytes())
        .unwrap_or(false);
    if !same {
        std::fs::create_dir_all(&dir)?;
        // Write to the side and move it over: a script being read by a
        // running python must never be seen half written
        let tmp = dir.join(format!("{name}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, text)?;
        if let Err(err) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err.into());
        }
    }
    Ok(path)
}

/// A working Python 3, found once per process. `None` when there isn't one
/// that can run without asking the user to install something first.
pub fn python() -> Option<PathBuf> {
    static PYTHON: OnceLock<Option<PathBuf>> = OnceLock::new();
    PYTHON
        .get_or_init(|| {
            let found = find_python();
            log::debug!("python for the helpers: {found:?}");
            found
        })
        .clone()
}

fn is_file(p: &Path) -> bool {
    p.is_file()
}

fn search_path(names: &[&str], skip: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        if skip(&dir) {
            continue;
        }
        for name in names {
            let candidate = dir.join(name);
            if is_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(windows)]
fn quiet_command(program: &Path) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = std::process::Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(not(windows))]
fn quiet_command(program: &Path) -> std::process::Command {
    std::process::Command::new(program)
}

/// Whether `python` is a Python 3 that runs: the Microsoft Store puts a
/// `python.exe` on the PATH that only opens the Store
fn runs_python3(python: &Path) -> bool {
    quiet_command(python)
        .args(["-c", "import sys; sys.exit(0 if sys.version_info >= (3, 8) else 1)"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(windows)]
fn find_python() -> Option<PathBuf> {
    // python.exe on the PATH, but not the Store's stand-in in WindowsApps
    let in_store_dir = |dir: &Path| {
        dir.to_string_lossy()
            .to_ascii_lowercase()
            .contains("\\microsoft\\windowsapps")
    };
    if let Some(p) = search_path(&["python.exe"], in_store_dir) {
        if runs_python3(&p) {
            return Some(p);
        }
    }
    // The py launcher knows the installed versions
    if let Some(py) = search_path(&["py.exe"], in_store_dir) {
        if let Ok(out) = quiet_command(&py)
            .args(["-3", "-c", "import sys; print(sys.executable)"])
            .stdin(std::process::Stdio::null())
            .output()
        {
            let exe = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if out.status.success() && !exe.is_empty() && Path::new(&exe).is_file() {
                return Some(PathBuf::from(exe));
            }
        }
    }
    // The usual places of an installer that wasn't told to touch the PATH
    let mut roots = vec![];
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("Programs").join("Python"));
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(pf) = std::env::var_os(var) {
            roots.push(PathBuf::from(pf));
        }
    }
    for root in roots {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.file_name()
                            .map(|n| n.to_string_lossy().to_ascii_lowercase().starts_with("python3"))
                            .unwrap_or(false)
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Newest first: Python313 sorts after Python39 only by length
        dirs.sort_by_key(|p| {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            (name.len(), name)
        });
        for dir in dirs.into_iter().rev() {
            let exe = dir.join("python.exe");
            if exe.is_file() && runs_python3(&exe) {
                return Some(exe);
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn find_python() -> Option<PathBuf> {
    // An app opened from the Finder or the Dock gets a PATH of only the
    // system directories, so look where Python is usually installed first
    let home = &*crate::HOME_DIR;
    for p in [
        PathBuf::from("/opt/homebrew/bin/python3"),
        PathBuf::from("/usr/local/bin/python3"),
        PathBuf::from("/Library/Frameworks/Python.framework/Versions/Current/bin/python3"),
        home.join(".pyenv/shims/python3"),
    ] {
        if is_file(&p) && runs_python3(&p) {
            return Some(p);
        }
    }
    if let Some(p) = search_path(&["python3"], |dir| dir == Path::new("/usr/bin")) {
        if runs_python3(&p) {
            return Some(p);
        }
    }
    // /usr/bin/python3 is a stand-in that asks to install the command line
    // developer tools when they aren't there; use the real one inside them
    if let Ok(out) = std::process::Command::new("/usr/bin/xcode-select")
        .arg("-p")
        .stderr(std::process::Stdio::null())
        .output()
    {
        if out.status.success() {
            let dev = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
            for p in [dev.join("usr/bin/python3"), dev.join("Library/Frameworks/Python3.framework/Versions/Current/bin/python3")] {
                if is_file(&p) && runs_python3(&p) {
                    return Some(p);
                }
            }
        }
    }
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
fn find_python() -> Option<PathBuf> {
    let p = search_path(&["python3", "python"], |_| false)?;
    runs_python3(&p).then_some(p)
}

/// What to tell someone who has no Python 3, so the AI can work. The
/// language is an argument as the configuration asks while it is loaded
pub fn python_missing_hint(lang: UiLanguage) -> &'static str {
    use UiLanguage::*;
    if cfg!(windows) {
        match lang {
            English => {
                "The AI needs Python 3.8 or later. Install it from https://www.python.org/downloads/ \
                 with “Add python.exe to PATH” ticked, then reopen WezTerm."
            }
            TraditionalChinese => {
                "AI 助手要用 Python 3（3.8 或更新）。到 https://www.python.org/downloads/ 下載安裝，\
                 安裝時勾選“Add python.exe to PATH”，裝好後重開 WezTerm。"
            }
            SimplifiedChinese => {
                "AI 助手要用 Python 3（3.8 或更新）。到 https://www.python.org/downloads/ 下载安装，\
                 安装时勾选“Add python.exe to PATH”，装好后重开 WezTerm。"
            }
        }
    } else if cfg!(target_os = "macos") {
        match lang {
            English => {
                "The AI needs Python 3. Run xcode-select --install in a terminal (Apple's command line \
                 tools include it), or brew install python with Homebrew, then reopen WezTerm."
            }
            TraditionalChinese => {
                "AI 助手要用 Python 3。在終端裡執行 xcode-select --install 裝蘋果的命令列工具（自帶 Python 3），\
                 或者用 Homebrew 執行 brew install python，裝好後重開 WezTerm。"
            }
            SimplifiedChinese => {
                "AI 助手要用 Python 3。在终端里运行 xcode-select --install 安装苹果的命令行工具（自带 Python 3），\
                 或者用 Homebrew 运行 brew install python，装好后重开 WezTerm。"
            }
        }
    } else {
        match lang {
            English => {
                "The AI needs Python 3. Install python3 with your package manager, then reopen WezTerm."
            }
            TraditionalChinese => {
                "AI 助手要用 Python 3，請用系統的包管理器安裝 python3，裝好後重開 WezTerm。"
            }
            SimplifiedChinese => {
                "AI 助手要用 Python 3，请用系统的包管理器安装 python3，装好后重开 WezTerm。"
            }
        }
    }
}

/// The build number of Windows (22000 and up is Windows 11); `None`
/// elsewhere or when it can't be read
#[cfg(windows)]
pub fn windows_build() -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let key: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0"
        .encode_utf16()
        .collect();
    let value: Vec<u16> = "CurrentBuildNumber\0".encode_utf16().collect();
    let mut buf = [0u16; 32];
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().parse().ok()
}

#[cfg(not(windows))]
pub fn windows_build() -> Option<u32> {
    None
}

/// Information about an installed system font family, exposed to Lua via
/// `wezterm.system_fonts(refresh)`.
#[derive(Debug, Clone, Serialize, ToDynamic, PartialEq, Eq)]
pub struct SystemFont {
    /// Family name to pass to `wezterm.font(...)`, e.g. `"Hack"` or `"PingFang SC"`.
    pub family: String,
    /// Localized display name (e.g. `"苹方-简"`), or the same as `family`.
    pub localized_name: String,
    /// Whether the font family is reported as monospace by the system.
    pub monospace: bool,
    /// Whether the font family advertises Chinese (`zh*`) language support.
    pub chinese: bool,
    /// Whether the font file lives outside `/System/` (e.g. `~/Library/Fonts` or `/Library/Fonts`).
    pub user_installed: bool,
}

/// Enumerates installed system fonts (macOS via CoreText; empty on other platforms).
/// Results are cached for the lifetime of the process unless `refresh` is true.
pub fn system_fonts(refresh: bool) -> Vec<SystemFont> {
    static CACHE: OnceLock<Mutex<Option<Vec<SystemFont>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if !refresh {
        if let Ok(guard) = cache.lock() {
            if let Some(fonts) = guard.as_ref() {
                return fonts.clone();
            }
        }
    }
    let fonts = enumerate_system_fonts();
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(fonts.clone());
    }
    fonts
}

#[cfg(target_os = "macos")]
fn enumerate_system_fonts() -> Vec<SystemFont> {
    use core_foundation::array::{CFArray, CFArrayGetCount, CFArrayGetValueAtIndex};
    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::{CFString, CFStringRef};
    use core_text::font::{new_from_descriptor, CTFontRef};
    use core_text::font_collection::create_for_all_families;
    use core_text::font_descriptor::{
        kCTFontFamilyNameAttribute, kCTFontLanguagesAttribute, kCTFontSymbolicTrait,
        kCTFontTraitsAttribute, CTFontDescriptor, CTFontDescriptorCopyAttribute,
        CTFontDescriptorCopyLocalizedAttribute, CTFontSymbolicTraits, SymbolicTraitAccessors,
    };
    use std::collections::BTreeMap;

    #[link(name = "CoreText", kind = "framework")]
    extern "C" {
        fn CTFontCopyAttribute(font: CTFontRef, attribute: CFStringRef) -> CFTypeRef;
    }

    fn copy_string_attr(desc: &CTFontDescriptor, attr: CFStringRef) -> Option<String> {
        unsafe {
            let ptr = CTFontDescriptorCopyAttribute(desc.as_concrete_TypeRef(), attr);
            if ptr.is_null() {
                return None;
            }
            let val = CFType::wrap_under_create_rule(ptr);
            val.downcast::<CFString>().map(|s| s.to_string())
        }
    }

    fn copy_localized_family(desc: &CTFontDescriptor) -> Option<String> {
        unsafe {
            let ptr = CTFontDescriptorCopyLocalizedAttribute(
                desc.as_concrete_TypeRef(),
                kCTFontFamilyNameAttribute,
                std::ptr::null_mut(),
            );
            if ptr.is_null() {
                return None;
            }
            let val = CFType::wrap_under_create_rule(ptr);
            val.downcast::<CFString>().map(|s| s.to_string())
        }
    }

    fn is_monospace_desc(desc: &CTFontDescriptor) -> bool {
        unsafe {
            let ptr = CTFontDescriptorCopyAttribute(
                desc.as_concrete_TypeRef(),
                kCTFontTraitsAttribute,
            );
            if ptr.is_null() {
                return false;
            }
            let val = CFType::wrap_under_create_rule(ptr);
            let Some(dict) = val.downcast::<CFDictionary>() else {
                return false;
            };
            let Some(raw) = dict.find(kCTFontSymbolicTrait as *const _) else {
                return false;
            };
            let trait_val = CFType::wrap_under_get_rule(*raw);
            let Some(num) = trait_val.downcast::<CFNumber>() else {
                return false;
            };
            num.to_i64()
                .map(|n| (n as CTFontSymbolicTraits).is_monospace())
                .unwrap_or(false)
        }
    }

    fn supports_chinese_desc(desc: &CTFontDescriptor) -> bool {
        let font = new_from_descriptor(desc, 0.0);
        unsafe {
            let ptr = CTFontCopyAttribute(font.as_concrete_TypeRef(), kCTFontLanguagesAttribute);
            if ptr.is_null() {
                return false;
            }
            let val = CFType::wrap_under_create_rule(ptr);
            let Some(arr) = val.downcast::<CFArray>() else {
                return false;
            };
            let arr_ref = arr.as_concrete_TypeRef();
            let count = CFArrayGetCount(arr_ref);
            for i in 0..count {
                let item = CFArrayGetValueAtIndex(arr_ref, i);
                if item.is_null() {
                    continue;
                }
                let item_val = CFType::wrap_under_get_rule(item);
                if let Some(lang) = item_val.downcast::<CFString>() {
                    let s = lang.to_string();
                    if s.get(..2).map_or(false, |s| s.eq_ignore_ascii_case("zh")) {
                        return true;
                    }
                }
            }
            false
        }
    }

    let collection = create_for_all_families();
    let Some(descriptors) = collection.get_descriptors() else {
        return Vec::new();
    };

    let mut by_family: BTreeMap<String, SystemFont> = BTreeMap::new();
    for descriptor in descriptors.iter() {
        let Some(family) = copy_string_attr(&descriptor, unsafe { kCTFontFamilyNameAttribute })
        else {
            continue;
        };
        if family.is_empty() || family.starts_with('.') {
            continue;
        }
        let Some(path) = descriptor.font_path() else {
            continue;
        };
        if !path.is_file() {
            continue;
        }
        let monospace = is_monospace_desc(&descriptor);
        let user_installed = !path.starts_with("/System/");

        if let Some(existing) = by_family.get_mut(&family) {
            existing.monospace |= monospace;
            existing.user_installed |= user_installed;
        } else {
            let localized_name =
                copy_localized_family(&descriptor).unwrap_or_else(|| family.clone());
            let chinese = supports_chinese_desc(&descriptor);
            by_family.insert(
                family.clone(),
                SystemFont {
                    family,
                    localized_name,
                    monospace,
                    chinese,
                    user_installed,
                },
            );
        }
    }

    by_family.into_values().collect()
}

#[cfg(not(target_os = "macos"))]
fn enumerate_system_fonts() -> Vec<SystemFont> {
    Vec::new()
}

/// The environment variable that tells a new GUI process to wait for the
/// one it replaces to have quit
pub const RESTART_AFTER_PID: &str = "WEZTERM_RESTART_AFTER_PID";

/// Starts this program again with the same arguments, to take over once
/// this process has quit: the restart of the settings. The new process waits
/// in `wait_for_replaced_process` before doing anything, otherwise it would
/// find this one still running and hand its window over to it.
pub fn spawn_replacement() -> anyhow::Result<u32> {
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(std::env::args_os().skip(1))
        .env(RESTART_AFTER_PID, std::process::id().to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let child = cmd.spawn()?;
    Ok(child.id())
}

/// Called first thing by a GUI process started by `spawn_replacement`:
/// waits (at most `limit`) for the process it replaces to have quit
pub fn wait_for_replaced_process(limit: std::time::Duration) {
    let pid = match std::env::var(RESTART_AFTER_PID) {
        Ok(pid) => pid,
        Err(_) => return,
    };
    // Not for the processes this one starts
    std::env::remove_var(RESTART_AFTER_PID);
    let pid: u32 = match pid.trim().parse() {
        Ok(pid) => pid,
        Err(_) => return,
    };
    let start = std::time::Instant::now();
    while start.elapsed() < limit && process_alive(pid) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return false;
        }
        let rc = WaitForSingleObject(handle, 0);
        CloseHandle(handle);
        rc == WAIT_TIMEOUT
    }
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    use nix::sys::signal::kill;
    use nix::unistd::Pid;
    match kill(Pid::from_raw(pid as i32), None) {
        Ok(()) => true,
        Err(nix::errno::Errno::EPERM) => true,
        Err(_) => false,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn the_builtin_files_are_there() {
        assert!(DEFAULT_CONFIG.contains("return config"));
        assert!(builtin_file_contents("snip_ai.py").unwrap().contains("def main"));
        // The same commands in every language
        let starter = |lang| -> Vec<(String, String)> {
            let json: serde_json::Value = serde_json::from_str(starter_snippets(lang)).unwrap();
            let groups = json["groups"].as_array().unwrap();
            json["snippets"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| {
                    let group = groups.iter().position(|g| g["name"] == s["group"]).unwrap();
                    (s["id"].to_string(), format!("{group} {}", s["run"]))
                })
                .collect()
        };
        let english = starter(UiLanguage::English);
        assert!(english.len() > 10);
        assert_eq!(english, starter(UiLanguage::TraditionalChinese));
        assert_eq!(english, starter(UiLanguage::SimplifiedChinese));
        let ai: serde_json::Value =
            serde_json::from_str(builtin_file_contents("ai_defaults.json").unwrap()).unwrap();
        for key in ["base_url", "model", "analyze_model", "api_key"] {
            assert_eq!(ai[key].as_str(), Some(""), "{key} in ai_defaults.json");
        }
        assert!(builtin_file_contents("nothing").is_none());
    }

    /// The settings page finds the font size on a line of its own, at the
    /// start of the line; the built-in configuration has the same default
    #[test]
    fn the_first_configuration_sets_the_font_size() {
        assert!(USER_CONFIG.contains(&format!("require '{DEFAULT_CONFIG_MODULE}'")));
        assert_eq!(USER_CONFIG.matches("\nconfig.font_size = ").count(), 1);
        assert!(USER_CONFIG.contains("\nconfig.font_size = 13\n"));
        assert!(DEFAULT_CONFIG.contains("\nlocal DEFAULT_FONT_SIZE = 13\n"));
        assert!(USER_CONFIG.ends_with("\nreturn config\n"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_system_fonts_enumerates_and_classifies() {
        let fonts = system_fonts(true);
        assert!(!fonts.is_empty(), "expected macOS system fonts");
        assert!(
            fonts.iter().all(|f| !f.family.is_empty() && !f.family.starts_with('.')),
            "hidden or empty family names must be filtered out"
        );
        // Sorted and unique by family name
        for pair in fonts.windows(2) {
            assert!(pair[0].family < pair[1].family);
        }
        // PingFang SC should be detected as a Chinese system font on macOS
        let pingfang = fonts.iter().find(|f| f.family == "PingFang SC");
        assert!(
            pingfang.map(|f| f.chinese).unwrap_or(false),
            "expected PingFang SC to be detected as a Chinese font"
        );
        // Menlo is always installed on macOS and should be flagged monospace
        let menlo = fonts.iter().find(|f| f.family == "Menlo");
        assert!(
            menlo.map(|f| f.monospace).unwrap_or(false),
            "expected Menlo to be detected as monospace"
        );
        // Cached call matches
        assert_eq!(system_fonts(false), fonts);
    }

    /// Evaluate the built-in configuration in Lua with the given theme prefs JSON
    #[cfg(target_os = "macos")]
    fn eval_default_config<T>(prefs: &str, inspect: impl FnOnce(&mlua::Table) -> T) -> T {
        static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let theme = std::env::temp_dir().join(format!("wezterm_prefs_{}.json", std::process::id()));
        std::fs::write(&theme, prefs).unwrap();
        let before = std::env::var_os("WEZTERM_THEME_FILE");
        std::env::set_var("WEZTERM_THEME_FILE", &theme);

        let lua = crate::lua::make_lua_context(Path::new("/tmp/wezterm_test.lua")).unwrap();
        // What other crates add to the wezterm module
        lua.globals().set("PREFS_JSON", prefs).unwrap();
        lua.load(
            r#"
local wezterm = require 'wezterm'
wezterm.target_triple = 'aarch64-apple-darwin'
wezterm.GLOBAL = wezterm.GLOBAL or {}
wezterm.procinfo = wezterm.procinfo or { pid = function() return 1 end }
wezterm.nerdfonts = wezterm.nerdfonts or setmetatable({}, { __index = function(_, k) return k end })
wezterm.json_parse = function(s)
  local prefs = {}
  for k, v in s:gmatch('"([%w_]+)":"([^"]*)"') do prefs[k] = v end
  return prefs
end
wezterm.json_encode = wezterm.json_encode or function() return '{}' end
            "#,
        )
        .exec()
        .unwrap();
        let config: mlua::Result<mlua::Table> = lua
            .load(DEFAULT_CONFIG)
            .set_name("=builtin:wezterm_default.lua")
            .eval();

        match before {
            Some(v) => std::env::set_var("WEZTERM_THEME_FILE", v),
            None => std::env::remove_var("WEZTERM_THEME_FILE"),
        }
        std::fs::remove_file(&theme).ok();

        let result = inspect(&config.unwrap());
        result
    }

    /// The families of `config.font` in the built-in configuration, with
    /// these preferences
    #[cfg(target_os = "macos")]
    fn terminal_families(prefs: &str) -> Vec<String> {
        eval_default_config(prefs, |config| {
            let font: mlua::Table = config.get("font").unwrap();
            let list: mlua::Table = font.get("font").unwrap();
            list.sequence_values::<mlua::Table>()
                .map(|f| f.unwrap().get::<_, String>("family").unwrap())
                .collect()
        })
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_font_of_the_terminal_on_macos() {
        const MAPLE: &str = "Maple Mono NF CN (WezTerm bundled)";
        // The bundled font unless another one is chosen, or when that one
        // is gone
        assert_eq!(terminal_families("{}")[0], MAPLE);
        assert_eq!(terminal_families(r#"{"font_en":"No Such Font"}"#)[0], MAPLE);
        // Chinese comes from PingFang in the language of the interface
        let menlo = terminal_families(r#"{"font_en":"Menlo","language":"zh-CN"}"#);
        assert_eq!(menlo[..3], ["Menlo", "Symbols Nerd Font Mono", "PingFang SC"]);
        let menlo = terminal_families(r#"{"font_en":"Menlo"}"#);
        assert_eq!(menlo[2], "PingFang TC");
        // or from the font chosen for it
        let menlo = terminal_families(r#"{"font_en":"Menlo","font_zh":"bundled"}"#);
        assert_eq!(menlo[2], MAPLE);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn light_themes_have_legible_contrast_and_bold_rules() {
        use crate::SrgbaTuple;
        use std::str::FromStr;

        for theme_id in [
            "pine",
            "graphite",
            "neutral",
            "ink",
            "termius",
            "tokyo-night",
            "github",
            "catppuccin",
        ] {
            let prefs = format!(r#"{{"theme":"{theme_id}","mode":"light"}}"#);
            eval_default_config(&prefs, |config| {
                let min_contrast: f32 = config.get("text_min_contrast_ratio").unwrap();
                assert!(
                    (min_contrast - 2.5).abs() < 0.01,
                    "{}: expected text_min_contrast_ratio=2.5, got {}",
                    theme_id,
                    min_contrast
                );

                let scheme_name: String = config.get("color_scheme").unwrap();
                let schemes: mlua::Table = config.get("color_schemes").unwrap();
                let scheme: mlua::Table = schemes
                    .get(scheme_name.as_str())
                    .unwrap_or_else(|_| panic!("{}: missing scheme {}", theme_id, scheme_name));

                let bg_hex: String = scheme.get("background").unwrap();
                let fg_hex: String = scheme.get("foreground").unwrap();
                let bg = SrgbaTuple::from_str(&bg_hex).unwrap().to_linear();
                let fg = SrgbaTuple::from_str(&fg_hex).unwrap().to_linear();
                assert!(
                    fg.contrast_ratio(&bg) >= 11.5,
                    "{}: fg {} on {} contrast too low: {}",
                    theme_id,
                    fg_hex,
                    bg_hex,
                    fg.contrast_ratio(&bg)
                );

                let ansi: Vec<String> = scheme
                    .get::<_, mlua::Table>("ansi")
                    .unwrap()
                    .sequence_values::<String>()
                    .map(|v| v.unwrap())
                    .collect();
                let brights: Vec<String> = scheme
                    .get::<_, mlua::Table>("brights")
                    .unwrap()
                    .sequence_values::<String>()
                    .map(|v| v.unwrap())
                    .collect();
                assert_eq!(ansi.len(), 8);
                assert_eq!(brights.len(), 8);

                // ansi[0] (black) and chromatic colors 1..=6 must be vivid and legible,
                // while ansi[7]/brights[7] stay soft light gray for \e[47m/\e[107m pills.
                let black = SrgbaTuple::from_str(&ansi[0]).unwrap().to_linear();
                let br_black = SrgbaTuple::from_str(&brights[0]).unwrap().to_linear();
                assert!(black.contrast_ratio(&bg) >= 11.5);
                assert!(br_black.contrast_ratio(&bg) >= 3.2);

                for i in 1..=6 {
                    let a = SrgbaTuple::from_str(&ansi[i]).unwrap().to_linear();
                    let b = SrgbaTuple::from_str(&brights[i]).unwrap().to_linear();
                    assert!(
                        a.contrast_ratio(&bg) >= 3.1,
                        "{}: ansi[{}] {} on {} contrast {}",
                        theme_id,
                        i,
                        ansi[i],
                        bg_hex,
                        a.contrast_ratio(&bg)
                    );
                    assert!(
                        b.contrast_ratio(&bg) >= 4.0,
                        "{}: brights[{}] {} on {} contrast {}",
                        theme_id,
                        i,
                        brights[i],
                        bg_hex,
                        b.contrast_ratio(&bg)
                    );
                    assert_ne!(
                        ansi[i], brights[i],
                        "{}: ansi[{}] and brights[{}] should be distinct",
                        theme_id, i, i
                    );
                }

                // Light mode defines distinct Bold (#000000) and Half (soft gray) rules
                let rules: mlua::Table = config.get("font_rules").unwrap();
                assert_eq!(rules.raw_len(), 4, "{}: expected 4 font_rules", theme_id);
                let bold_rule: mlua::Table = rules.get(1).unwrap();
                let bold_font: mlua::Table = bold_rule.get("font").unwrap();
                let bold_fg_hex: String = bold_font.get("foreground").unwrap();
                let bold_fg = SrgbaTuple::from_str(&bold_fg_hex).unwrap().to_linear();
                assert!(
                    bold_fg.contrast_ratio(&bg) > fg.contrast_ratio(&bg),
                    "{}: bold fg {} should be darker than normal fg {}",
                    theme_id,
                    bold_fg_hex,
                    fg_hex
                );
            });
        }

        // Dark mode should leave text_min_contrast_ratio unset
        eval_default_config(r#"{"theme":"ink","mode":"dark"}"#, |config| {
            let min_contrast: Option<f32> = config.get("text_min_contrast_ratio").unwrap();
            assert!(min_contrast.is_none());
        });
    }
}
