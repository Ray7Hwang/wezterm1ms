//! Windows: puts a pane's console input back the way a shell expects it after
//! a program left it changed (261218; why and when: mux/src/console_input.rs).
//!
//! Only a process in that console can do it, so the GUI starts itself as
//! `wezterm-gui __reset-console-input <pid>`: a process with no console of
//! its own, which joins the console of `<pid>` and writes the reset there.

use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use winapi::um::consoleapi::{GetConsoleMode, SetConsoleMode, WriteConsoleW};
use winapi::um::wincon::{AttachConsole, FreeConsole, ENABLE_VIRTUAL_TERMINAL_PROCESSING};

pub const COMMAND: &str = "__reset-console-input";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The reset itself takes a few milliseconds; past this, give up rather than
/// hold up the key that is waiting for it
const TIMEOUT: Duration = Duration::from_secs(1);

/// The command line of this process, if it is that helper
pub fn requested() -> Option<u32> {
    let mut args = std::env::args().skip(1);
    if args.next()? != COMMAND {
        return None;
    }
    args.next()?.parse().ok()
}

/// The helper: joins the console of `pid` and writes the reset to it
pub fn run(pid: u32) -> i32 {
    match write_reset(pid) {
        Ok(()) => 0,
        Err(err) => {
            log::error!("{COMMAND} {pid}: {err:#}");
            1
        }
    }
}

fn write_reset(pid: u32) -> anyhow::Result<()> {
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 {
            anyhow::bail!("AttachConsole: {}", std::io::Error::last_os_error());
        }
    }
    let result = (|| {
        let out = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("CONOUT$")?;
        let handle = out.as_raw_handle() as _;
        let text: Vec<u16> = mux::console_input::RESET_SEQUENCE.encode_utf16().collect();
        unsafe {
            // Whatever the shell left it at, this has to be read as a
            // sequence and not shown
            let mut mode = 0;
            let had_mode = GetConsoleMode(handle, &mut mode) != 0;
            if had_mode && mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING == 0 {
                SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            }
            let mut written = 0;
            let ok = WriteConsoleW(
                handle,
                text.as_ptr() as _,
                text.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            );
            if had_mode && mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING == 0 {
                SetConsoleMode(handle, mode);
            }
            if ok == 0 {
                anyhow::bail!("WriteConsoleW: {}", std::io::Error::last_os_error());
            }
        }
        Ok(())
    })();
    unsafe {
        FreeConsole();
    }
    result
}

/// For mux::console_input::set_reset_hook: runs the helper for `pid` and
/// waits for it
pub fn reset(pid: u32) -> bool {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(_) => return false,
    };
    let mut child = match Command::new(exe)
        .arg(COMMAND)
        .arg(pid.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(child) => child,
        Err(err) => {
            log::warn!("{COMMAND}: can't start: {err:#}");
            return false;
        }
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if started.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(2)),
            _ => {
                let _ = child.kill();
                return false;
            }
        }
    }
}
