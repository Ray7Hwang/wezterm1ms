//! Windows: puts the console's input back the way a shell expects it once a
//! program that changed it is gone (261218).
//!
//! What we type goes through the console host (OpenConsole) before a program
//! gets it, and a program can change how the host hands it over. Codex turns
//! on win32-input-mode (`ESC[?9001h`) and doesn't turn it off when it quits
//! on Ctrl+C: from then on bash gets every key as text like
//! `ESC[53;6;53;1;0;1_`, Enter included, and the tab is unusable. Nothing we
//! send as input can change that; it takes a program writing `ESC[?9001l` to
//! the console. So once a program has been seen running in a pane's console,
//! a thread waits for it to quit; when only shells are left, the GUI starts
//! a small process of its own that joins that console and writes it (see
//! `set_reset_hook`). Input that comes while that happens waits for it.

use crate::localpane::{is_console_host, is_shell_name};
use parking_lot::Mutex;
use procinfo::LocalProcessInfo;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    OpenProcess, WaitForSingleObject, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE,
};

/// What a program may have left switched on that no shell wants:
/// win32-input-mode
pub const RESET_SEQUENCE: &str = "\u{1b}[?9001l";

static RESET_HOOK: OnceLock<fn(u32) -> bool> = OnceLock::new();

/// Set by the GUI: writes `RESET_SEQUENCE` to the console that the process
/// with this pid is in, and returns whether that worked. Without it (the mux
/// server) nothing gets reset.
pub fn set_reset_hook(hook: fn(u32) -> bool) {
    let _ = RESET_HOOK.set(hook);
}

/// The program most recently started in the console of the shell `root`,
/// if any. Processes without a console, and console hosts, don't count.
pub(crate) fn youngest_program(root: &LocalProcessInfo) -> Option<u32> {
    fn walk<'a>(proc: &'a LocalProcessInfo, found: &mut Option<&'a LocalProcessInfo>) {
        for child in proc.children.values() {
            if child.console == 0 || is_console_host(&child.name) {
                continue;
            }
            if !is_shell_name(&child.name)
                && found.map_or(true, |f| child.start_time >= f.start_time)
            {
                *found = Some(child);
            }
            walk(child, found);
        }
    }
    let mut found = None;
    walk(root, &mut found);
    found.map(|p| p.pid)
}

/// A program running in a pane's console, held open to wait for it
struct Program {
    pid: u32,
    // a HANDLE, kept as an integer so that it can go to another thread
    handle: isize,
}

impl Program {
    fn open(pid: u32) -> Option<Self> {
        let handle =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            None
        } else {
            Some(Self {
                pid,
                handle: handle as isize,
            })
        }
    }

    fn is_running(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle as _, 0) == WAIT_TIMEOUT }
    }

    fn wait(&self) {
        unsafe {
            WaitForSingleObject(self.handle as _, INFINITE);
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle as _);
        }
    }
}

/// Per pane
#[derive(Default)]
pub(crate) struct Watch {
    /// Whether a thread is waiting for a program in this console. Held while
    /// that thread looks at what is left and resets, so input waits for it.
    watching: Arc<Mutex<bool>>,
}

impl Watch {
    /// Before input goes to the console. `find` gives the pid of the shell
    /// the pane started and of the youngest program in its console, from a
    /// cached snapshot; it is called only when no program is being watched.
    pub fn before_input(&self, find: impl FnOnce() -> Option<(u32, Option<u32>)>) {
        let Some(reset) = RESET_HOOK.get().copied() else {
            return;
        };
        let mut watching = self.watching.lock();
        if *watching {
            return;
        }
        let Some((shell, Some(pid))) = find() else {
            return;
        };
        // None when it runs elevated or already quit: the next input looks again
        let Some(program) = Program::open(pid) else {
            return;
        };
        let shared = Arc::clone(&self.watching);
        let spawned = std::thread::Builder::new()
            .name("console-input-watch".into())
            .spawn(move || watch(shell, program, shared, reset));
        *watching = spawned.is_ok();
    }
}

/// Waits for the programs in the console of `shell` to quit, then resets
fn watch(shell: u32, mut program: Program, watching: Arc<Mutex<bool>>, reset: fn(u32) -> bool) {
    let mut retries = 0;
    loop {
        program.wait();
        let mut watching = watching.lock();
        let Some(root) = LocalProcessInfo::with_root_pid(shell) else {
            // The shell is gone, and with it the console
            *watching = false;
            return;
        };
        match youngest_program(&root) {
            None => {
                let ok = reset(shell);
                log::debug!("console of {shell}: a program quit; reset its input: {ok}");
                *watching = false;
                return;
            }
            // The snapshot can still list the one that just quit: look again
            Some(pid) if pid == program.pid && retries < 50 => {
                retries += 1;
                drop(watching);
                std::thread::sleep(Duration::from_millis(20));
            }
            Some(pid) => match Program::open(pid) {
                // Another one, maybe the one that started the program that
                // quit (codex runs under node): wait for that one too
                Some(next) if next.is_running() => {
                    retries = 0;
                    program = next;
                }
                _ => {
                    *watching = false;
                    return;
                }
            },
        }
    }
}
