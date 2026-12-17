//! What comes inside the program so that it works the first time it is
//! opened, before anyone has written a configuration (261204):
//!
//! * `wezterm_default.lua`, the configuration used when there is no
//!   `wezterm.lua` anywhere. A configuration of one's own can start from it
//!   with `local config = require 'wezterm_default'` and change a few things.
//! * `wezterm_user.lua`, such a configuration of one's own, written to
//!   `~/.wezterm.lua` by the GUI the first time it starts and finds no
//!   wezterm.lua (261214); the font size is set there.
//! * helper files the configuration and the sidebar read: a starter library
//!   of commands. They are written out to `DATA_DIR/builtin/` when first
//!   asked for, and again when the program carries a different copy (after
//!   an update). The AI used to be one of them, snip_ai.py run by Python; it
//!   is part of the program since 261216 (wezterm-gui's aicli.rs).
//! * small questions about the machine the Lua configuration can't answer by
//!   itself without starting a process, such as which build of Windows this is.
use crate::UiLanguage;
use serde::Serialize;
use std::path::PathBuf;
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
    ("snippets.en.json", include_str!("builtin/snippets.en.json")),
    ("snippets.zh-TW.json", include_str!("builtin/snippets.zh-TW.json")),
    ("snippets.zh-CN.json", include_str!("builtin/snippets.zh-CN.json")),
];

/// Files written out along with another one, which reads them from its
/// own directory: (file, what goes with it). None since the AI moved into
/// the program (261216)
const COMPANIONS: &[(&str, &str)] = &[];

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
        // reader must never see it half written
        let tmp = dir.join(format!("{name}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, text)?;
        if let Err(err) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err.into());
        }
    }
    Ok(path)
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
        let _guard = TEST_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let theme = std::env::temp_dir().join(format!("wezterm_prefs_{}.json", std::process::id()));
        std::fs::write(&theme, prefs).unwrap();
        let before = std::env::var_os("WEZTERM_THEME_FILE");
        std::env::set_var("WEZTERM_THEME_FILE", &theme);

        let lua = crate::lua::make_lua_context(std::path::Path::new("/tmp/wezterm_test.lua")).unwrap();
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

    static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn alt_m_passes_through_to_agy_and_opens_launcher_otherwise() {
        use crate::keyassignment::{KeyAssignment, LauncherFlags};
        use crate::keys::KeyNoAction;
        use crate::lua::make_lua_context;
        use luahelper::from_lua_value_dynamic;
        use wezterm_dynamic::FromDynamic;
        use wezterm_input_types::{KeyCode, Modifiers};

        let _guard = TEST_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let theme = std::env::temp_dir().join(format!(
            "wezterm_alt_m_prefs_{}.json",
            std::process::id()
        ));
        std::fs::write(&theme, "{}").unwrap();
        let before = std::env::var_os("WEZTERM_THEME_FILE");
        std::env::set_var("WEZTERM_THEME_FILE", &theme);

        let lua = make_lua_context(std::path::Path::new("/tmp/wezterm_alt_m_test.lua")).unwrap();
        lua.load(
            r#"
local wezterm = require 'wezterm'
wezterm.target_triple = 'aarch64-apple-darwin'
wezterm.GLOBAL = wezterm.GLOBAL or {}
wezterm.procinfo = {
  pid = function() return 1 end,
  get_info_for_pid = function(pid)
    return _G.__MOCK_PROCS and _G.__MOCK_PROCS[pid] or nil
  end,
}
wezterm.nerdfonts = wezterm.nerdfonts or setmetatable({}, { __index = function(_, k) return k end })
wezterm.json_parse = function() return {} end
wezterm.json_encode = function() return '{}' end
            "#,
        )
        .exec()
        .unwrap();

        let config: mlua::Table = lua
            .load(DEFAULT_CONFIG)
            .set_name("=builtin:wezterm_default.lua")
            .eval()
            .unwrap();

        match before {
            Some(v) => std::env::set_var("WEZTERM_THEME_FILE", v),
            None => std::env::remove_var("WEZTERM_THEME_FILE"),
        }
        std::fs::remove_file(&theme).ok();

        let keys: mlua::Table = config.get("keys").unwrap();
        let mut alt_m_event: Option<String> = None;
        for entry in keys.sequence_values::<mlua::Table>() {
            let entry = entry.unwrap();
            let key: String = entry.get("key").unwrap();
            let mods: Option<String> = entry.get("mods").unwrap();
            if key == "phys:M" && mods.as_deref() == Some("ALT") {
                let action_val: mlua::Value = entry.get("action").unwrap();
                let dyn_val = from_lua_value_dynamic(action_val).unwrap();
                let action = KeyAssignment::from_dynamic(&dyn_val, Default::default()).unwrap();
                if let KeyAssignment::EmitEvent(name) = action {
                    alt_m_event = Some(name);
                } else {
                    panic!("expected EmitEvent for Alt+M, got {:?}", action);
                }
                break;
            }
        }

        let event_name = alt_m_event.expect("phys:M ALT binding not found in config.keys");
        let reg_key = format!("wezterm-event-{event_name}");
        let handlers: mlua::Table = lua.named_registry_value(&reg_key).unwrap();
        let callback: mlua::Function = handlers.get(1).unwrap();
        lua.globals().set("__ALT_M_CB", callback).unwrap();

        let run_case = |setup_lua: &str| -> KeyAssignment {
            let val: mlua::Value = lua
                .load(&format!(
                    r#"
local performed = nil
local win = {{
  perform_action = function(_, action, _)
    performed = action
  end,
}}
_G.__MOCK_PROCS = {{}}
{setup_lua}
__ALT_M_CB(win, pane)
return performed
                    "#
                ))
                .eval()
                .unwrap();
            let dyn_val = from_lua_value_dynamic(val).unwrap();
            KeyAssignment::from_dynamic(&dyn_val, Default::default()).unwrap()
        };

        let expect_send_alt_m = |action: KeyAssignment, case: &str| match action {
            KeyAssignment::SendKey(KeyNoAction { key, mods }) => {
                assert_eq!(
                    key.resolve(Default::default()),
                    KeyCode::Char('m'),
                    "{}: expected 'm'",
                    case
                );
                assert_eq!(mods, Modifiers::ALT, "{}: expected ALT", case);
            }
            other => panic!("{}: expected SendKey Alt+m, got {:?}", case, other),
        };

        let expect_launcher = |action: KeyAssignment, case: &str| match action {
            KeyAssignment::ShowLauncherArgs(args) => {
                assert!(
                    args.flags
                        .contains(LauncherFlags::FUZZY | LauncherFlags::DOMAINS),
                    "{}: unexpected launcher flags {:?}",
                    case,
                    args.flags
                );
            }
            other => panic!("{}: expected ShowLauncherArgs, got {:?}", case, other),
        };

        // 1. Local shell -> launcher
        expect_launcher(
            run_case(
                r#"
local pane = {
  get_domain_name = function() return 'local' end,
  get_foreground_process_info = function()
    return { pid = 10, ppid = 1, name = 'zsh', executable = '/bin/zsh', argv = { '-zsh' } }
  end,
  get_foreground_process_name = function() return '/bin/zsh' end,
  get_user_vars = function() return {} end,
}
                "#,
            ),
            "local zsh",
        );

        // 2. Local shell right after agy exited (stale user_vars before 1s cleanup) -> launcher
        expect_launcher(
            run_case(
                r#"
local pane = {
  get_domain_name = function() return 'local' end,
  get_foreground_process_info = function()
    return { pid = 10, ppid = 1, name = 'zsh', executable = '/bin/zsh', argv = { '-zsh' } }
  end,
  get_foreground_process_name = function() return '/bin/zsh' end,
  get_user_vars = function()
    return { program_app = 'antigravity', program_status = 'idle' }
  end,
}
                "#,
            ),
            "local zsh with stale agy user_vars",
        );

        // 3. Local agy running directly -> pass through Alt+M
        expect_send_alt_m(
            run_case(
                r#"
local pane = {
  get_domain_name = function() return 'local' end,
  get_foreground_process_info = function()
    return {
      pid = 20,
      ppid = 10,
      name = 'agy',
      executable = '/Users/tester/.local/bin/agy',
      argv = { 'agy', '--dangerously-skip-permissions' },
    }
  end,
  get_foreground_process_name = function() return '/Users/tester/.local/bin/agy' end,
  get_user_vars = function() return {} end,
}
                "#,
            ),
            "local agy foreground",
        );

        // 4. Local child process under agy (e.g. cargo/zsh spawned by agy) -> pass through Alt+M
        expect_send_alt_m(
            run_case(
                r#"
_G.__MOCK_PROCS[20] = { pid = 20, ppid = 10, name = 'agy', executable = '/Users/tester/.local/bin/agy', argv = { 'agy' } }
_G.__MOCK_PROCS[10] = { pid = 10, ppid = 1, name = 'zsh', executable = '/bin/zsh', argv = { '-zsh' } }
local pane = {
  get_domain_name = function() return 'local' end,
  get_foreground_process_info = function()
    return { pid = 30, ppid = 20, name = 'cargo', executable = '/usr/bin/cargo', argv = { 'cargo', 'test' } }
  end,
  get_foreground_process_name = function() return '/usr/bin/cargo' end,
  get_user_vars = function() return {} end,
}
                "#,
            ),
            "local child under agy",
        );

        // 5. Local ssh running remote agy (OSC 7501 program_app) -> pass through Alt+M
        expect_send_alt_m(
            run_case(
                r#"
_G.__MOCK_PROCS[10] = { pid = 10, ppid = 1, name = 'zsh', executable = '/bin/zsh', argv = { '-zsh' } }
local pane = {
  get_domain_name = function() return 'local' end,
  get_foreground_process_info = function()
    return { pid = 25, ppid = 10, name = 'ssh', executable = '/usr/bin/ssh', argv = { 'ssh', 'lm' } }
  end,
  get_foreground_process_name = function() return '/usr/bin/ssh' end,
  get_user_vars = function()
    return { program_app = 'antigravity', program_status = 'working' }
  end,
}
                "#,
            ),
            "ssh with remote agy",
        );

        // 6. Local ssh without agy -> launcher
        expect_launcher(
            run_case(
                r#"
local pane = {
  get_domain_name = function() return 'local' end,
  get_foreground_process_info = function()
    return { pid = 25, ppid = 10, name = 'ssh', executable = '/usr/bin/ssh', argv = { 'ssh', 'lm' } }
  end,
  get_foreground_process_name = function() return '/usr/bin/ssh' end,
  get_user_vars = function() return {} end,
}
                "#,
            ),
            "ssh without agy",
        );

        // 7. Remote mux domain with agy -> pass through Alt+M
        expect_send_alt_m(
            run_case(
                r#"
local pane = {
  get_domain_name = function() return 'SSH:prod' end,
  get_user_vars = function()
    return { program_app = 'antigravity', program_status = 'idle' }
  end,
}
                "#,
            ),
            "remote domain with agy",
        );

        // 8. Remote mux domain after agy exited -> launcher
        expect_launcher(
            run_case(
                r#"
local pane = {
  get_domain_name = function() return 'SSH:prod' end,
  get_user_vars = function()
    return { program_app = 'antigravity', program_status = 'done', program_exited = '1' }
  end,
}
                "#,
            ),
            "remote domain after agy exited",
        );
    }

    #[test]
    fn cmd_or_ctrl_click_opens_hyperlink_with_and_without_mouse_reporting() {
        use crate::keyassignment::{KeyAssignment, MouseEventTrigger};
        use crate::keys::Mouse;
        use crate::lua::make_lua_context;
        use luahelper::from_lua_value_dynamic;
        use wezterm_dynamic::FromDynamic;
        use wezterm_input_types::Modifiers;
        use wezterm_term::input::MouseButton;

        let _guard = TEST_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        for (triple, expected_mod) in [
            ("aarch64-apple-darwin", Modifiers::SUPER),
            ("x86_64-pc-windows-msvc", Modifiers::CTRL),
        ] {
            let theme = std::env::temp_dir().join(format!(
                "wezterm_mouse_prefs_{}_{}.json",
                triple,
                std::process::id()
            ));
            std::fs::write(&theme, "{}").unwrap();
            let before = std::env::var_os("WEZTERM_THEME_FILE");
            std::env::set_var("WEZTERM_THEME_FILE", &theme);

            let lua = make_lua_context(std::path::Path::new("/tmp/wezterm_mouse_test.lua"))
                .unwrap();
            lua.load(&format!(
                r#"
local wezterm = require 'wezterm'
wezterm.target_triple = '{triple}'
wezterm.GLOBAL = wezterm.GLOBAL or {{}}
wezterm.procinfo = {{ pid = function() return 1 end }}
wezterm.nerdfonts = setmetatable({{}}, {{ __index = function(_, k) return k end }})
wezterm.json_parse = function() return {{}} end
wezterm.json_encode = function() return '{{}}' end
                "#
            ))
            .exec()
            .unwrap();

            let config: mlua::Table = lua
                .load(DEFAULT_CONFIG)
                .set_name("=builtin:wezterm_default.lua")
                .eval()
                .unwrap();

            match before {
                Some(v) => std::env::set_var("WEZTERM_THEME_FILE", v),
                None => std::env::remove_var("WEZTERM_THEME_FILE"),
            }
            std::fs::remove_file(&theme).ok();

            let bindings_tbl: mlua::Table = config.get("mouse_bindings").unwrap();
            let bindings: Vec<Mouse> = bindings_tbl
                .sequence_values::<mlua::Value>()
                .map(|v| {
                    let dyn_val = from_lua_value_dynamic(v.unwrap()).unwrap();
                    Mouse::from_dynamic(&dyn_val, Default::default()).unwrap()
                })
                .collect();

            for reporting in [false, true] {
                let has_up = bindings.iter().any(|b| {
                    b.mods.mods == expected_mod
                        && b.mods.mouse_reporting == reporting
                        && b.event
                            == MouseEventTrigger::Up {
                                streak: 1,
                                button: MouseButton::Left,
                            }
                        && b.action == KeyAssignment::OpenLinkAtMouseCursor
                });
                assert!(
                    has_up,
                    "{}: missing Up Left OpenLinkAtMouseCursor for mods={:?} mouse_reporting={}",
                    triple, expected_mod, reporting
                );

                let has_down = bindings.iter().any(|b| {
                    b.mods.mods == expected_mod
                        && b.mods.mouse_reporting == reporting
                        && b.event
                            == MouseEventTrigger::Down {
                                streak: 1,
                                button: MouseButton::Left,
                            }
                        && b.action == KeyAssignment::Nop
                });
                assert!(
                    has_down,
                    "{}: missing Down Left Nop for mods={:?} mouse_reporting={}",
                    triple, expected_mod, reporting
                );
            }
        }
    }

    #[test]
    fn document_hyperlink_rules_and_open_uri_resolve_local_files() {
        use crate::lua::make_lua_context;
        use luahelper::from_lua_value_dynamic;
        use termwiz::hyperlink::Rule;
        use wezterm_dynamic::FromDynamic;

        let _guard = TEST_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let base = std::env::temp_dir().join(format!(
            "wezterm_doc_link_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let project = base.join("project");
        let docs = project.join("docs");
        let home = base.join("home");
        let home_docs = home.join("Documents");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::create_dir_all(&home_docs).unwrap();

        let readme = project.join("README.md");
        let guide = docs.join("guide.md");
        let chinese_doc = home_docs.join("lighter积分.xlsx");
        let spaced_pdf = base.join("My Notes 文档.pdf");
        let hash_note = base.join("note#1.md");
        let rust_file = project.join("main.rs");
        for f in [
            &readme,
            &guide,
            &chinese_doc,
            &spaced_pdf,
            &hash_note,
            &rust_file,
        ] {
            std::fs::write(f, b"ok").unwrap();
        }

        let theme = base.join("prefs.json");
        std::fs::write(&theme, "{}").unwrap();
        let before = std::env::var_os("WEZTERM_THEME_FILE");
        std::env::set_var("WEZTERM_THEME_FILE", &theme);

        let lua =
            make_lua_context(std::path::Path::new("/tmp/wezterm_doc_link_test.lua")).unwrap();
        let home_str = home.to_string_lossy().replace('\\', "\\\\").replace('\'', "\\'");
        // The handler strips the leading / of file:///C:/... only on Windows,
        // so the test has to claim the platform it really runs on
        let triple = if cfg!(windows) {
            "x86_64-pc-windows-msvc"
        } else {
            "aarch64-apple-darwin"
        };
        // wezterm.read_dir is registered by wezterm-gui, not by this crate; the
        // handler needs it to find non-ASCII file names that io.open misses on Windows
        let read_dir = lua
            .create_function(|_, dir: String| {
                let entries = std::fs::read_dir(&dir).map_err(mlua::Error::external)?;
                Ok(entries
                    .filter_map(|e| e.ok())
                    .map(|e| e.path().to_string_lossy().to_string())
                    .collect::<Vec<_>>())
            })
            .unwrap();
        lua.globals().set("__TEST_READ_DIR", read_dir).unwrap();
        lua.load(&format!(
            r#"
local wezterm = require 'wezterm'
wezterm.read_dir = __TEST_READ_DIR
wezterm.target_triple = '{triple}'
wezterm.home_dir = '{home_str}'
wezterm.hostname = function() return 'macbook.local' end
wezterm.open_with = function(target) _G.__OPENED = target end
wezterm.GLOBAL = wezterm.GLOBAL or {{}}
wezterm.procinfo = {{ pid = function() return 1 end }}
wezterm.nerdfonts = setmetatable({{}}, {{ __index = function(_, k) return k end }})
wezterm.json_parse = function() return {{}} end
wezterm.json_encode = function() return '{{}}' end
            "#
        ))
        .exec()
        .unwrap();

        let config: mlua::Table = lua
            .load(DEFAULT_CONFIG)
            .set_name("=builtin:wezterm_default.lua")
            .eval()
            .unwrap();

        match before {
            Some(v) => std::env::set_var("WEZTERM_THEME_FILE", v),
            None => std::env::remove_var("WEZTERM_THEME_FILE"),
        }

        // 1. Verify hyperlink rules compile cleanly and match URLs & document paths accurately
        let rules_tbl: mlua::Table = config.get("hyperlink_rules").unwrap();
        let rules: Vec<Rule> = rules_tbl
            .sequence_values::<mlua::Value>()
            .map(|v| {
                let dyn_val = from_lua_value_dynamic(v.unwrap()).unwrap();
                Rule::from_dynamic(&dyn_val, Default::default()).unwrap()
            })
            .collect();

        let first_uri = |line: &str| -> Option<String> {
            Rule::match_hyperlinks(line, &rules)
                .into_iter()
                .next()
                .map(|m| m.link.uri().to_string())
        };

        assert_eq!(
            first_uri("See https://example.com/docs/guide.md now").as_deref(),
            Some("https://example.com/docs/guide.md")
        );
        assert_eq!(
            first_uri("Open /Users/tester/docs/notes.md#L10-L20 please").as_deref(),
            Some("wezterm-file:/Users/tester/docs/notes.md#L10-L20")
        );
        assert_eq!(
            first_uri("File ~/Documents/lighter积分.xlsx here").as_deref(),
            Some("wezterm-file:~/Documents/lighter积分.xlsx")
        );
        assert_eq!(
            first_uri("Relative ./docs/guide.md and more").as_deref(),
            Some("wezterm-file:./docs/guide.md")
        );
        assert_eq!(
            first_uri("Check ../README.md:42 done").as_deref(),
            Some("wezterm-file:../README.md:42")
        );
        assert_eq!(
            first_uri("At config/src/builtin.rs:100:5 error").as_deref(),
            Some("wezterm-file:config/src/builtin.rs:100:5")
        );
        assert_eq!(
            first_uri("打開「README.md」檢視").as_deref(),
            Some("wezterm-file:README.md")
        );
        assert_eq!(
            first_uri("Report REPORT.PDF ready").as_deref(),
            Some("wezterm-file:REPORT.PDF")
        );
        assert_eq!(
            first_uri("Error at main.rs:42").as_deref(),
            Some("wezterm-file:main.rs:42")
        );
        assert_eq!(
            first_uri(r"Win C:\Users\me\spec.docx ok").as_deref(),
            Some(r"wezterm-file:C:\Users\me\spec.docx")
        );

        // Non-document tokens must not falsely match
        for non_match in [
            "visit docs.rs for crates",
            "check config.keys and window.focus",
            "tag v20261217.2 version 1.2.3",
            "github.com without scheme",
        ] {
            assert_eq!(
                first_uri(non_match),
                None,
                "unexpected hyperlink match for {:?}",
                non_match
            );
        }

        // 2. Verify open-uri event resolves and opens local files while leaving web URLs untouched
        let handlers: mlua::Table = lua.named_registry_value("wezterm-event-open-uri").unwrap();
        let cb: mlua::Function = handlers.get(1).unwrap();
        lua.globals().set("__OPEN_URI_CB", cb).unwrap();

        let emit = |uri: &str, cwd: &std::path::Path, domain: &str| -> (Option<bool>, Option<String>) {
            lua.globals().set("__URI", uri).unwrap();
            lua.globals()
                .set("__CWD", cwd.to_string_lossy().to_string())
                .unwrap();
            lua.globals().set("__DOM", domain).unwrap();
            let (ret, opened): (Option<bool>, Option<String>) = lua
                .load(
                    r#"
_G.__OPENED = nil
local pane = {
  get_domain_name = function() return __DOM end,
  get_current_working_dir = function() return { file_path = __CWD } end,
}
local ret = __OPEN_URI_CB({}, pane, __URI)
return ret, _G.__OPENED
                    "#,
                )
                .eval()
                .unwrap();
            (ret, opened)
        };

        // file:// URIs are built the way real programs emit them: file:///C:/dir on
        // Windows (the drive is not the host), file:///dir elsewhere
        let file_uri = |p: &std::path::Path| -> String {
            let s = p.to_string_lossy().replace('\\', "/");
            if s.starts_with('/') {
                format!("file://{}", s)
            } else {
                format!("file:///{}", s)
            }
        };
        // A file:// URI yields a forward-slash path on Windows, which opens fine
        let slashes = |r: (Option<bool>, Option<String>)| {
            (r.0, r.1.map(|s| s.replace('\\', "/")))
        };
        let opened = |p: &std::path::Path| {
            (Some(false), Some(p.to_string_lossy().replace('\\', "/")))
        };

        // Web URL -> returns nil (passes through to system default browser)
        assert_eq!(
            emit("https://github.com/Ray7Hwang/wezterm1ms", &project, "local"),
            (None, None)
        );

        // file:// URI with #L line range (e.g. agy links)
        let file_uri_with_lines = format!("{}#L10-L20", file_uri(&readme));
        assert_eq!(
            slashes(emit(&file_uri_with_lines, &project, "local")),
            opened(&readme)
        );

        // file:// URI with percent-encoded spaces & UTF-8 CJK
        let encoded_pdf_uri = format!(
            "{}/My%20Notes%20%E6%96%87%E6%A1%A3.pdf#page=2",
            file_uri(&base)
        );
        assert_eq!(
            slashes(emit(&encoded_pdf_uri, &project, "local")),
            opened(&spaced_pdf)
        );

        // file:// URI whose filename literally contains '#' (%23) plus #L10 fragment
        let encoded_hash_uri = format!("{}/note%231.md#L10", file_uri(&base));
        assert_eq!(
            slashes(emit(&encoded_hash_uri, &project, "local")),
            opened(&hash_note)
        );

        // Remote host file:// URI must not open locally
        assert_eq!(
            emit("file://remote-box/etc/hosts", &project, "local"),
            (Some(false), None)
        );

        // Relative ./ and ../ paths resolved against pane CWD
        assert_eq!(
            emit("wezterm-file:./docs/guide.md#L5", &project, "local"),
            (Some(false), Some(guide.to_string_lossy().to_string()))
        );
        assert_eq!(
            emit("wezterm-file:../README.md:12", &docs, "local"),
            (Some(false), Some(readme.to_string_lossy().to_string()))
        );

        // Bare document and code:line in CWD
        assert_eq!(
            emit("wezterm-file:README.md", &project, "local"),
            (Some(false), Some(readme.to_string_lossy().to_string()))
        );
        assert_eq!(
            emit("wezterm-file:main.rs:42:3", &project, "local"),
            (Some(false), Some(rust_file.to_string_lossy().to_string()))
        );

        // Home (~/) path with CJK filename
        assert_eq!(
            emit("wezterm-file:~/Documents/lighter积分.xlsx", &project, "local"),
            (Some(false), Some(chinese_doc.to_string_lossy().to_string()))
        );

        // Non-existent relative path does not invoke open_with
        assert_eq!(
            emit("wezterm-file:./does_not_exist.md", &project, "local"),
            (Some(false), None)
        );

        // Remote mux domain relative path must not open local files
        assert_eq!(
            emit("wezterm-file:README.md", &project, "SSH:prod"),
            (Some(false), None)
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
