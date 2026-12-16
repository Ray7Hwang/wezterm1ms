//! Single file deployment for Windows.
//!
//! The files that an installation normally keeps next to the executable (see
//! ci/windows-installer.iss) are appended to the executable by the
//! `__pack-runtime` command, and unpacked on first use into a directory that
//! is specific to that build. An executable without this payload, such as the
//! plain output of cargo, behaves the same as it would without this module.
//!
//! The rest of the code keeps looking for those files by their bare names.
//! That works out without changing it, as Windows resolves a bare name to a
//! module of that name that is already loaded, wherever that was loaded from.
//!
//! Layout of a packed executable:
//!   executable | zstd(file count, (name, size, content)...) | footer
//! with the footer being: payload length (u64), build id (u64), MAGIC.

use anyhow::{anyhow, bail, ensure, Context};
use std::convert::TryInto;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::IntoRawHandle;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};
use winapi::shared::minwindef::DWORD;
use winapi::um::handleapi::{CloseHandle, DuplicateHandle, INVALID_HANDLE_VALUE};
use winapi::um::libloaderapi::{LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};
use winapi::um::processenv::{GetStdHandle, SetStdHandle};
use winapi::um::processthreadsapi::GetCurrentProcess;
use winapi::um::winbase::{STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
use winapi::um::wincon::{AttachConsole, ATTACH_PARENT_PROCESS};
use winapi::um::winnt::DUPLICATE_SAME_ACCESS;

const MAGIC: &[u8; 8] = b"WZRUNTM1";
const FOOTER_LEN: u64 = 24;
const COMPRESSION_LEVEL: i32 = 19;
const PACK_COMMAND: &str = "__pack-runtime";
const COMPLETE_MARKER: &str = ".complete";
const STALE_AFTER: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// What the wezterm cli executable handles, and wezterm-gui doesn't;
/// this executable runs them with the code of the former (wezterm_cli)
const CLI_COMMANDS: &[&str] = &[
    "cli",
    "imgcat",
    "set-working-directory",
    "record",
    "replay",
    "shell-completion",
    "help",
    "--version",
    "-V",
    "--help",
    "-h",
];
/// Commands of wezterm-gui that only print something. The wezterm cli
/// executable would pass --attach-parent-console when delegating these to us.
const PRINTING_COMMANDS: &[&str] = &["ls-fonts", "show-keys"];
/// In dependency order: libEGL.dll loads libGLESv2.dll
const ANGLE: &[&str] = &["libGLESv2.dll", "libEGL.dll"];

struct Payload {
    offset: u64,
    len: u64,
    id: u64,
}

fn find_payload(exe: &Path) -> anyhow::Result<Option<Payload>> {
    let mut file = File::open(exe).with_context(|| format!("open {}", exe.display()))?;
    let size = file.metadata()?.len();
    let footer_start = match size.checked_sub(FOOTER_LEN) {
        Some(start) => start,
        None => return Ok(None),
    };
    file.seek(SeekFrom::Start(footer_start))?;
    let mut footer = [0u8; FOOTER_LEN as usize];
    file.read_exact(&mut footer)?;
    if &footer[16..] != MAGIC {
        return Ok(None);
    }
    let len = u64::from_le_bytes(footer[0..8].try_into()?);
    let id = u64::from_le_bytes(footer[8..16].try_into()?);
    let offset = footer_start
        .checked_sub(len)
        .ok_or_else(|| anyhow!("{} has a corrupt payload", exe.display()))?;
    Ok(Some(Payload { offset, len, id }))
}

fn runtime_root() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| config::HOME_DIR.join("AppData").join("Local"))
        .join("wezterm")
        .join("runtime")
}

fn unpack(exe: &Path, payload: &Payload, dir: &Path) -> anyhow::Result<()> {
    let mut file = File::open(exe)?;
    file.seek(SeekFrom::Start(payload.offset))?;
    let mut decoder = zstd::stream::read::Decoder::new(file.take(payload.len))?;

    let count = read_u64(&mut decoder)?;
    for _ in 0..count {
        let mut name = vec![0u8; read_u64(&mut decoder)? as usize];
        decoder.read_exact(&mut name)?;
        let name = String::from_utf8(name)?;
        ensure!(
            Path::new(&name).file_name() == Some(OsStr::new(&name)),
            "bad file name {name} in payload"
        );
        let size = read_u64(&mut decoder)?;
        let path = dir.join(&name);
        let mut out = File::create(&path).with_context(|| format!("create {}", path.display()))?;
        let copied = std::io::copy(&mut (&mut decoder).take(size), &mut out)?;
        ensure!(copied == size, "{name} is truncated in payload");
    }
    Ok(())
}

fn read_u64(reader: &mut impl Read) -> anyhow::Result<u64> {
    let mut bytes = [0u8; 8];
    reader.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

/// Returns the directory holding the files of this build, unpacking them if
/// need be, or None if this executable has no payload.
fn ensure_unpacked() -> anyhow::Result<Option<PathBuf>> {
    let exe = std::env::current_exe().context("resolve executable path")?;
    let payload = match find_payload(&exe)? {
        Some(payload) => payload,
        None => return Ok(None),
    };

    let root = runtime_root();
    let name = format!("{:016x}", payload.id);
    let dir = root.join(&name);
    if dir.join(COMPLETE_MARKER).exists() {
        return Ok(Some(dir));
    }

    // Unpack on the side, so that another instance that is starting up at the
    // same time only ever gets to see a complete directory.
    let scratch = root.join(format!("{name}.{}.tmp", std::process::id()));
    fs::create_dir_all(&scratch).with_context(|| format!("create {}", scratch.display()))?;
    let result = unpack(&exe, &payload, &scratch)
        .and_then(|()| Ok(File::create(scratch.join(COMPLETE_MARKER)).map(|_| ())?))
        .and_then(|()| {
            fs::rename(&scratch, &dir).or_else(|err| {
                if dir.join(COMPLETE_MARKER).exists() {
                    Ok(())
                } else {
                    Err(err).with_context(|| format!("rename to {}", dir.display()))
                }
            })
        });
    if scratch.exists() {
        let _ = fs::remove_dir_all(&scratch);
    }
    result?;

    remove_stale(&root, &dir);
    Ok(Some(dir))
}

/// Keeps the files of previous builds from piling up. They are kept around
/// for a while, as such a build may well still be running.
fn remove_stale(root: &Path, current: &Path) {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        if path == current {
            continue;
        }
        let age = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok());
        if age.map_or(false, |age| age > STALE_AFTER) {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn run_and_wait(cmd: &mut Command) -> i32 {
    match cmd.status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(err) => {
            eprintln!("failed to run {:?}: {err:#}", cmd.get_program());
            1
        }
    }
}

fn std_handle_is_usable(id: DWORD) -> bool {
    unsafe {
        let handle = GetStdHandle(id);
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return false;
        }
        let process = GetCurrentProcess();
        let mut duplicate = std::ptr::null_mut();
        if DuplicateHandle(
            process,
            handle,
            process,
            &mut duplicate,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        ) == 0
        {
            return false;
        }
        CloseHandle(duplicate);
        true
    }
}

/// Attaches to the console of the parent, returning false if it doesn't have one
pub fn attach_parent_console() -> bool {
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
        return false;
    }
    // A shell with nothing redirected has no reason to tell a windows subsystem
    // process about its standard handles, and that leaves it with unusable
    // ones, which would prevent it from spawning a process that inherits them.
    for (id, device) in [
        (STD_INPUT_HANDLE, "CONIN$"),
        (STD_OUTPUT_HANDLE, "CONOUT$"),
        (STD_ERROR_HANDLE, "CONOUT$"),
    ] {
        if !std_handle_is_usable(id) {
            if let Ok(file) = OpenOptions::new().read(true).write(true).open(device) {
                unsafe {
                    SetStdHandle(id, file.into_raw_handle() as _);
                }
            }
        }
    }
    true
}

/// Handles what has to happen before anything else gets a chance to look at
/// the command line. Returns the exit code if that took care of everything.
pub fn early_main() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let command = args.first().and_then(|arg| arg.to_str()).unwrap_or("");

    if command == PACK_COMMAND {
        return Some(match pack(&args[1..]) {
            Ok(()) => 0,
            Err(err) => {
                eprintln!("{err:#}");
                1
            }
        });
    }

    if CLI_COMMANDS.contains(&command) {
        // These used to run in a copy of the wezterm executable that came
        // with the payload; its code is part of this one now, so they run
        // right here. Being a windows subsystem program, this process has to
        // join the console of the shell to print anything there.
        attach_parent_console();
        wezterm_cli::run_as_cli();
    }

    // Tools expect a command called `wezterm`, so that name can be a hard link
    // to this executable. A running GUI only accepts requests from the path of
    // its own executable though, so let the GUI name handle it from here on.
    let exe = std::env::current_exe().ok()?;
    if exe.file_stem() == Some(OsStr::new("wezterm")) {
        let gui = exe.with_file_name("wezterm-gui.exe");
        if gui.exists() {
            return Some(run_and_wait(Command::new(gui).args(&args)));
        }
    }

    if PRINTING_COMMANDS.contains(&command) {
        attach_parent_console();
    }
    None
}

/// Must be called before the first pty or OpenGL context gets created.
/// Everything has a fallback to what the system provides, so a failure here
/// is not a reason to give up. That includes turning on prefer_egl by way of
/// a config reload: windows that are opened after that end up not using EGL.
pub fn prepare_runtime(config: &config::ConfigHandle) {
    let dir = match ensure_unpacked() {
        Ok(Some(dir)) => dir,
        Ok(None) => return,
        Err(err) => {
            log::error!("Failed to unpack runtime files: {err:#}");
            return;
        }
    };
    let angle: &[&str] = if config.prefer_egl { ANGLE } else { &[] };
    for name in ["conpty.dll"].iter().chain(angle) {
        let path = dir.join(name);
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let module = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_WITH_ALTERED_SEARCH_PATH,
            )
        };
        if module.is_null() {
            log::warn!(
                "Failed to load {}: {}",
                path.display(),
                std::io::Error::last_os_error()
            );
        }
    }
}

fn fnv1a(bytes: &[u8], mut hash: u64) -> u64 {
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// `__pack-runtime <output.exe> <name=path>...`
/// Writes a copy of this executable that has the given files appended.
fn pack(args: &[OsString]) -> anyhow::Result<()> {
    let (output, files) = args
        .split_first()
        .ok_or_else(|| anyhow!("usage: {PACK_COMMAND} <output.exe> <name=path>..."))?;

    let exe = std::env::current_exe()?;
    if find_payload(&exe)?.is_some() {
        bail!("{} already has a payload", exe.display());
    }
    let exe_bytes = fs::read(&exe)?;

    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), COMPRESSION_LEVEL)?;
    encoder.write_all(&(files.len() as u64).to_le_bytes())?;
    for file in files {
        let file = file
            .to_str()
            .ok_or_else(|| anyhow!("{file:?} is not UTF-8"))?;
        let (name, path) = file
            .split_once('=')
            .ok_or_else(|| anyhow!("{file} is not in name=path form"))?;
        let content = fs::read(path).with_context(|| format!("read {path}"))?;
        encoder.write_all(&(name.len() as u64).to_le_bytes())?;
        encoder.write_all(name.as_bytes())?;
        encoder.write_all(&(content.len() as u64).to_le_bytes())?;
        encoder.write_all(&content)?;
    }
    let payload = encoder.finish()?;
    let id = fnv1a(&payload, fnv1a(&exe_bytes, 0xcbf29ce484222325));

    let mut out = File::create(output).with_context(|| format!("create {output:?}"))?;
    out.write_all(&exe_bytes)?;
    out.write_all(&payload)?;
    out.write_all(&(payload.len() as u64).to_le_bytes())?;
    out.write_all(&id.to_le_bytes())?;
    out.write_all(MAGIC)?;
    Ok(())
}
