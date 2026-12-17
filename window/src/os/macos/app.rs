use crate::connection::{ConnectionOps, OpenFolderTarget};
use crate::macos::menu::RepresentedItem;
use crate::macos::{nsstring, nsstring_to_str};
use crate::menu::{Menu, MenuItem};
use crate::{ApplicationEvent, Connection};
use cocoa::appkit::{NSApplicationTerminateReply, NSFilenamesPboardType, NSStringPboardType};
use cocoa::base::{id, nil};
use cocoa::foundation::{NSArray, NSInteger};
use config::keyassignment::KeyAssignment;
use config::WindowCloseConfirmation;
use objc::declare::ClassDecl;
use objc::rc::StrongPtr;
use objc::runtime::{Class, Object, Sel, BOOL, NO, YES};
use objc::*;
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const CLS_NAME: &str = "WezTermAppDelegate";

/// When macOS launches the app for a non-default reason (such as a Finder
/// NSService or "Open With") and the event hasn't arrived yet by the time
/// `applicationDidFinishLaunching:` runs, wait briefly for the service/open
/// message before falling back to opening a default window.
const NON_DEFAULT_LAUNCH_GRACE: Duration = Duration::from_millis(500);

#[link(name = "AppKit", kind = "framework")]
extern "C" {
    static NSApplicationLaunchIsDefaultLaunchKey: id;
    static NSPasteboardURLReadingFileURLsOnlyKey: id;
}

extern "C" {
    fn getppid() -> i32;
}

struct LaunchState {
    external_open_received: bool,
    decision: Option<bool>,
    waiters: Vec<promise::Promise<bool>>,
}

impl LaunchState {
    fn new() -> Self {
        Self {
            external_open_received: false,
            decision: None,
            waiters: Vec::new(),
        }
    }
}

lazy_static::lazy_static! {
    static ref LAUNCH_STATE: Mutex<LaunchState> = Mutex::new(LaunchState::new());
}

fn reset_launch_state() {
    let mut state = LAUNCH_STATE.lock().unwrap();
    *state = LaunchState::new();
}

fn resolve_launch_decision(should_open_default: bool) {
    let waiters = {
        let mut state = LAUNCH_STATE.lock().unwrap();
        if state.decision.is_some() {
            return;
        }
        state.decision = Some(should_open_default);
        std::mem::take(&mut state.waiters)
    };
    for mut waiter in waiters {
        waiter.ok(should_open_default);
    }
}

fn mark_external_open_received() {
    {
        let mut state = LAUNCH_STATE.lock().unwrap();
        state.external_open_received = true;
    }
    resolve_launch_decision(false);
}

pub(crate) fn wait_for_default_window_launch() -> promise::Future<bool> {
    let mut state = LAUNCH_STATE.lock().unwrap();
    if let Some(decision) = state.decision {
        let mut promise = promise::Promise::new();
        promise.ok(decision);
        return promise.get_future().unwrap();
    }
    let mut promise = promise::Promise::new();
    let future = promise.get_future().unwrap();
    state.waiters.push(promise);
    future
}

unsafe fn notification_is_default_launch(notif: *mut Object) -> bool {
    if notif.is_null() {
        return true;
    }
    let user_info: id = msg_send![notif, userInfo];
    if user_info.is_null() {
        return true;
    }
    let val: id = msg_send![user_info, objectForKey: NSApplicationLaunchIsDefaultLaunchKey];
    if val.is_null() {
        return true;
    }
    let is_default: BOOL = msg_send![val, boolValue];
    is_default == YES
}

unsafe fn is_open_documents_apple_event() -> bool {
    let mgr: id = msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
    if mgr.is_null() {
        return false;
    }
    let event: id = msg_send![mgr, currentAppleEvent];
    if event.is_null() {
        return false;
    }
    let event_class: u32 = msg_send![event, eventClass];
    let event_id: u32 = msg_send![event, eventID];
    event_class == u32::from_be_bytes(*b"aevt") && event_id == u32::from_be_bytes(*b"odoc")
}

unsafe fn read_file_urls_from_pasteboard(pboard: *mut Object) -> Vec<(PathBuf, bool)> {
    let mut results = Vec::new();
    if pboard.is_null() {
        return results;
    }

    // Modern Finder / AppKit Services pasteboard format: file URLs
    let url_cls: id = class!(NSURL) as *const Class as id;
    let classes: id = NSArray::arrayWithObject(nil, url_cls);
    let yes_num: id = msg_send![class!(NSNumber), numberWithBool: YES];
    let options: id = msg_send![
        class!(NSDictionary),
        dictionaryWithObject: yes_num
        forKey: NSPasteboardURLReadingFileURLsOnlyKey
    ];
    let urls: id = msg_send![pboard, readObjectsForClasses: classes options: options];
    if !urls.is_null() {
        for i in 0..urls.count() {
            let url = urls.objectAtIndex(i);
            if url.is_null() {
                continue;
            }
            let is_file: BOOL = msg_send![url, isFileURL];
            if is_file != YES {
                continue;
            }
            let path_url: id = msg_send![url, filePathURL];
            let effective_url = if path_url.is_null() { url } else { path_url };
            let ns_path: id = msg_send![effective_url, path];
            if ns_path.is_null() {
                continue;
            }
            let path_str = nsstring_to_str(ns_path);
            if path_str.is_empty() {
                continue;
            }
            let has_dir_path: BOOL = msg_send![effective_url, hasDirectoryPath];
            results.push((PathBuf::from(path_str), has_dir_path == YES));
        }
    }

    // Legacy fallback used by some third-party file managers
    if results.is_empty() {
        let plist: id = msg_send![pboard, propertyListForType: NSFilenamesPboardType];
        if !plist.is_null() {
            let is_array: BOOL = msg_send![plist, isKindOfClass: class!(NSArray)];
            if is_array == YES {
                for i in 0..plist.count() {
                    let item = plist.objectAtIndex(i);
                    if item.is_null() {
                        continue;
                    }
                    let is_str: BOOL = msg_send![item, isKindOfClass: class!(NSString)];
                    if is_str == YES {
                        let path_str = nsstring_to_str(item);
                        if !path_str.is_empty() {
                            results.push((PathBuf::from(path_str), false));
                        }
                    }
                }
            }
        }
    }

    results
}

fn resolve_alias_path(path: &Path) -> Option<PathBuf> {
    let path_str = path.to_str()?;
    unsafe {
        let url: id = msg_send![class!(NSURL), fileURLWithPath: *nsstring(path_str)];
        if url.is_null() {
            return None;
        }
        // NSURLBookmarkResolutionWithoutUI (1 << 8) | NSURLBookmarkResolutionWithoutMounting (1 << 9)
        let options: usize = (1 << 8) | (1 << 9);
        let mut err: id = nil;
        let resolved: id = msg_send![
            class!(NSURL),
            URLByResolvingAliasFileAtURL: url
            options: options
            error: &mut err
        ];
        if resolved.is_null() {
            return None;
        }
        let ns_path: id = msg_send![resolved, path];
        if ns_path.is_null() {
            return None;
        }
        let resolved_str = nsstring_to_str(ns_path);
        if resolved_str.is_empty() {
            None
        } else {
            Some(PathBuf::from(resolved_str))
        }
    }
}

fn resolve_folder_candidate<F>(
    path: PathBuf,
    from_file_url: bool,
    has_dir_hint: bool,
    alias_resolver: F,
) -> Option<PathBuf>
where
    F: Fn(&Path) -> Option<PathBuf>,
{
    match std::fs::metadata(&path) {
        Ok(meta) if meta.is_dir() => Some(path),
        Ok(_) => {
            if let Some(target) = alias_resolver(&path) {
                if target != path {
                    match std::fs::metadata(&target) {
                        Ok(target_meta) if target_meta.is_dir() => return Some(target),
                        Ok(_) => {
                            if let Some(parent) = target.parent().filter(|p| p.is_dir()) {
                                return Some(parent.to_path_buf());
                            }
                        }
                        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
                            return Some(target);
                        }
                        Err(_) => {}
                    }
                }
            }
            path.parent()
                .filter(|p| p.is_dir())
                .map(Path::to_path_buf)
        }
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            if from_file_url || has_dir_hint {
                Some(path)
            } else {
                None
            }
        }
        Err(_) => None,
    }
}

fn strip_matching_quotes(s: &str) -> &str {
    let bytes = s.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn parse_single_text_path(line: &str, home_dir: Option<&Path>) -> Option<PathBuf> {
    let trimmed = strip_matching_quotes(line.trim()).trim();
    if trimmed.is_empty() {
        return None;
    }

    if trimmed.starts_with("file://") {
        return url::Url::parse(trimmed).ok()?.to_file_path().ok();
    }

    if trimmed == "~" {
        return home_dir.map(Path::to_path_buf);
    }

    if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = home_dir?;
        let candidate = home.join(rest);
        if candidate.exists() || !rest.contains('\\') {
            return Some(candidate);
        }
        if let Some(mut parts) = shlex::split(rest) {
            if parts.len() == 1 {
                return Some(home.join(parts.remove(0)));
            }
        }
        return Some(candidate);
    }

    if trimmed.starts_with('/') {
        let candidate = PathBuf::from(trimmed);
        if candidate.exists() || !trimmed.contains('\\') {
            return Some(candidate);
        }
        if let Some(mut parts) = shlex::split(trimmed) {
            if parts.len() == 1 {
                return Some(PathBuf::from(parts.remove(0)));
            }
        }
        return Some(candidate);
    }

    None
}

fn parse_plain_text_path_candidates(text: &str, home_dir: Option<&Path>) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|line| parse_single_text_path(line, home_dir))
        .collect()
}

fn dedup_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut unique = Vec::with_capacity(paths.len());
    for path in paths {
        if seen.insert(path.clone()) {
            unique.push(path);
        }
    }
    unique
}

unsafe fn extract_folders_from_pasteboard(pboard: *mut Object) -> Vec<PathBuf> {
    let mut folders = Vec::new();

    for (path, has_dir_hint) in read_file_urls_from_pasteboard(pboard) {
        if let Some(dir) = resolve_folder_candidate(path, true, has_dir_hint, resolve_alias_path) {
            folders.push(dir);
        }
    }

    if folders.is_empty() && !pboard.is_null() {
        let ns_str: id = msg_send![pboard, stringForType: NSStringPboardType];
        if !ns_str.is_null() {
            let text = nsstring_to_str(ns_str);
            let home = std::env::var_os("HOME").map(PathBuf::from);
            for candidate in parse_plain_text_path_candidates(text, home.as_deref()) {
                if let Some(dir) =
                    resolve_folder_candidate(candidate, false, false, resolve_alias_path)
                {
                    folders.push(dir);
                }
            }
        }
    }

    dedup_paths(folders)
}

#[repr(transparent)]
struct ServiceErrorOut(*mut *mut Object);

unsafe impl Encode for ServiceErrorOut {
    fn encode() -> Encoding {
        unsafe { Encoding::from_str("^@") }
    }
}

fn handle_folder_service(
    pboard: *mut Object,
    error: ServiceErrorOut,
    target: OpenFolderTarget,
) {
    let paths = unsafe { extract_folders_from_pasteboard(pboard) };
    log::debug!("macos folder service target={target:?} paths={paths:?}");
    if paths.is_empty() {
        log::warn!("macos folder service: no valid folder found on pasteboard");
        if !error.0.is_null() {
            unsafe {
                *error.0 = nsstring("No valid folder path was found.").autorelease();
            }
        }
        return;
    }

    mark_external_open_received();
    if let Some(conn) = Connection::get() {
        conn.dispatch_app_event(ApplicationEvent::OpenFolders { paths, target });
    }
}

extern "C" fn new_wezterm_window_at_folder(
    _this: &mut Object,
    _sel: Sel,
    pboard: *mut Object,
    _user_data: *mut Object,
    error: ServiceErrorOut,
) {
    handle_folder_service(pboard, error, OpenFolderTarget::NewWindow);
}

extern "C" fn new_wezterm_tab_at_folder(
    _this: &mut Object,
    _sel: Sel,
    pboard: *mut Object,
    _user_data: *mut Object,
    error: ServiceErrorOut,
) {
    handle_folder_service(pboard, error, OpenFolderTarget::NewTab);
}

extern "C" fn application_should_terminate(
    _self: &mut Object,
    _sel: Sel,
    _app: *mut Object,
) -> u64 {
    log::debug!("application termination requested");
    unsafe {
        match config::configuration().window_close_confirmation {
            WindowCloseConfirmation::NeverPrompt => terminate_now(),
            WindowCloseConfirmation::AlwaysPrompt => {
                let alert: id = msg_send![class!(NSAlert), alloc];
                let alert: id = msg_send![alert, init];
                let message_text = nsstring("Terminate WezTerm?");
                let info_text = nsstring("Detach and close all panes and terminate wezterm?");
                let cancel = nsstring("Cancel");
                let ok = nsstring("Ok");

                let () = msg_send![alert, setMessageText: message_text];
                let () = msg_send![alert, setInformativeText: info_text];
                let () = msg_send![alert, addButtonWithTitle: cancel];
                let () = msg_send![alert, addButtonWithTitle: ok];
                #[allow(non_upper_case_globals)]
                const NSModalResponseCancel: NSInteger = 1000;
                #[allow(non_upper_case_globals, dead_code)]
                const NSModalResponseOK: NSInteger = 1001;
                let result: NSInteger = msg_send![alert, runModal];
                log::info!("alert result is {result}");

                if result == NSModalResponseCancel {
                    NSApplicationTerminateReply::NSTerminateCancel as u64
                } else {
                    terminate_now()
                }
            }
        }
    }
}

fn terminate_now() -> u64 {
    if let Some(conn) = Connection::get() {
        conn.terminate_message_loop();
    }
    NSApplicationTerminateReply::NSTerminateNow as u64
}

extern "C" fn application_will_finish_launching(
    _self: &mut Object,
    _sel: Sel,
    _notif: *mut Object,
) {
    log::debug!("application_will_finish_launching");
}

extern "C" fn application_did_finish_launching(this: &mut Object, _sel: Sel, notif: *mut Object) {
    let is_default_launch = unsafe { notification_is_default_launch(notif) };
    log::debug!("application_did_finish_launching is_default_launch={is_default_launch}");
    unsafe {
        (*this).set_ivar("launched", YES);
    }

    let launched_by_launchd = unsafe { getppid() == 1 };
    let already_handled = LAUNCH_STATE.lock().unwrap().external_open_received;
    if already_handled {
        resolve_launch_decision(false);
    } else if is_default_launch || !launched_by_launchd {
        resolve_launch_decision(true);
    } else {
        promise::spawn::spawn_into_main_thread(async move {
            async_io::Timer::after(NON_DEFAULT_LAUNCH_GRACE).await;
            resolve_launch_decision(true);
        })
        .detach();
    }
}

extern "C" fn application_open_untitled_file(
    this: &mut Object,
    _sel: Sel,
    _app: *mut Object,
) -> BOOL {
    let launched: BOOL = unsafe { *this.get_ivar("launched") };
    log::debug!("application_open_untitled_file launched={launched}");
    if let Some(conn) = Connection::get() {
        if launched == YES {
            conn.dispatch_app_event(ApplicationEvent::PerformKeyAssignment(
                KeyAssignment::SpawnWindow,
            ));
        }
        return YES;
    }
    NO
}

extern "C" fn wezterm_perform_key_assignment(
    _self: &mut Object,
    _sel: Sel,
    menu_item: *mut Object,
) {
    let menu_item = crate::os::macos::menu::MenuItem::with_menu_item(menu_item);
    // Safe because weztermPerformKeyAssignment: is only used with KeyAssignment
    let action = menu_item.get_represented_item();
    log::debug!("wezterm_perform_key_assignment {action:?}",);
    match action {
        Some(RepresentedItem::KeyAssignment(action)) => {
            if let Some(conn) = Connection::get() {
                conn.dispatch_app_event(ApplicationEvent::PerformKeyAssignment(action));
            }
        }
        None => {}
    }
}

extern "C" fn application_open_file(
    this: &mut Object,
    _sel: Sel,
    _app: *mut Object,
    file_name: *mut Object,
) -> BOOL {
    if file_name.is_null() {
        return NO;
    }
    let launched: BOOL = unsafe { *this.get_ivar("launched") };
    let allow_open = launched == YES || unsafe { is_open_documents_apple_event() };
    if !allow_open {
        return NO;
    }

    let file_name = unsafe { nsstring_to_str(file_name) }.to_string();
    let Some(conn) = Connection::get() else {
        return NO;
    };

    log::debug!("application_open_file {file_name}");
    mark_external_open_received();

    let path = PathBuf::from(&file_name);
    if std::fs::metadata(&path).map(|m| m.is_dir()).unwrap_or(false) {
        conn.dispatch_app_event(ApplicationEvent::OpenFolders {
            paths: vec![path],
            target: OpenFolderTarget::NewWindow,
        });
        return YES;
    }

    if let Some(target) = resolve_alias_path(&path) {
        if target != path
            && std::fs::metadata(&target)
                .map(|m| m.is_dir())
                .unwrap_or(false)
        {
            conn.dispatch_app_event(ApplicationEvent::OpenFolders {
                paths: vec![target],
                target: OpenFolderTarget::NewWindow,
            });
            return YES;
        }
    }

    conn.dispatch_app_event(ApplicationEvent::OpenCommandScript(file_name));
    YES
}

extern "C" fn application_dock_menu(
    _self: &mut Object,
    _sel: Sel,
    _app: *mut Object,
) -> *mut Object {
    let dock_menu = Menu::new_with_title("");
    let new_window_item =
        MenuItem::new_with("New Window", Some(sel!(weztermPerformKeyAssignment:)), "");
    new_window_item
        .set_represented_item(RepresentedItem::KeyAssignment(KeyAssignment::SpawnWindow));
    dock_menu.add_item(&new_window_item);
    dock_menu.autorelease()
}

fn get_class() -> &'static Class {
    Class::get(CLS_NAME).unwrap_or_else(|| {
        let mut cls = ClassDecl::new(CLS_NAME, class!(NSObject))
            .expect("Unable to register application delegate class");

        cls.add_ivar::<BOOL>("launched");

        unsafe {
            cls.add_method(
                sel!(applicationShouldTerminate:),
                application_should_terminate as extern "C" fn(&mut Object, Sel, *mut Object) -> u64,
            );
            cls.add_method(
                sel!(applicationWillFinishLaunching:),
                application_will_finish_launching as extern "C" fn(&mut Object, Sel, *mut Object),
            );
            cls.add_method(
                sel!(applicationDidFinishLaunching:),
                application_did_finish_launching as extern "C" fn(&mut Object, Sel, *mut Object),
            );
            cls.add_method(
                sel!(application:openFile:),
                application_open_file
                    as extern "C" fn(&mut Object, Sel, *mut Object, *mut Object) -> BOOL,
            );
            cls.add_method(
                sel!(applicationDockMenu:),
                application_dock_menu
                    as extern "C" fn(&mut Object, Sel, *mut Object) -> *mut Object,
            );
            cls.add_method(
                sel!(weztermPerformKeyAssignment:),
                wezterm_perform_key_assignment as extern "C" fn(&mut Object, Sel, *mut Object),
            );
            cls.add_method(
                sel!(applicationOpenUntitledFile:),
                application_open_untitled_file
                    as extern "C" fn(&mut Object, Sel, *mut Object) -> BOOL,
            );
            cls.add_method(
                sel!(newWezTermWindowAtFolder:userData:error:),
                new_wezterm_window_at_folder
                    as extern "C" fn(&mut Object, Sel, *mut Object, *mut Object, ServiceErrorOut),
            );
            cls.add_method(
                sel!(newWezTermTabAtFolder:userData:error:),
                new_wezterm_tab_at_folder
                    as extern "C" fn(&mut Object, Sel, *mut Object, *mut Object, ServiceErrorOut),
            );
        }

        cls.register()
    })
}

pub fn create_app_delegate() -> StrongPtr {
    reset_launch_state();
    let cls = get_class();
    unsafe {
        let delegate: *mut Object = msg_send![cls, alloc];
        let delegate: *mut Object = msg_send![delegate, init];
        (*delegate).set_ivar("launched", NO);
        StrongPtr::new(delegate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn parse_plain_text_paths_handles_quotes_tilde_file_urls_and_multiline() {
        let home = PathBuf::from("/Users/tester");
        let input = "\
            \"/tmp/a b\"\n\
            '~/work/project'\n\
            ~\n\
            file:///Users/tester/My%20Folder\n\
            not a path\n\
            \n";
        let parsed = parse_plain_text_path_candidates(input, Some(&home));
        assert_eq!(
            parsed,
            vec![
                PathBuf::from("/tmp/a b"),
                PathBuf::from("/Users/tester/work/project"),
                PathBuf::from("/Users/tester"),
                PathBuf::from("/Users/tester/My Folder"),
            ]
        );
    }

    #[test]
    fn parse_plain_text_paths_unescapes_shell_spaces_when_raw_missing() {
        let home = PathBuf::from("/Users/tester");
        let parsed = parse_plain_text_path_candidates(
            "/nonexistent/My\\ Folder\n~/My\\ Docs",
            Some(&home),
        );
        assert_eq!(
            parsed,
            vec![
                PathBuf::from("/nonexistent/My Folder"),
                PathBuf::from("/Users/tester/My Docs"),
            ]
        );
    }

    #[test]
    fn resolve_folder_candidate_handles_dirs_files_symlinks_and_aliases() {
        let base = std::env::temp_dir().join(format!(
            "wezterm_macos_service_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let dir = base.join("folder");
        let target_dir = base.join("alias_target");
        let file = dir.join("note.txt");
        let alias_file = base.join("fake_alias");
        let dir_link = base.join("dir_symlink");
        let file_link = base.join("file_symlink");

        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&target_dir).unwrap();
        fs::write(&file, b"hello").unwrap();
        fs::write(&alias_file, b"alias").unwrap();
        symlink(&dir, &dir_link).unwrap();
        symlink(&file, &file_link).unwrap();

        // Direct folder
        assert_eq!(
            resolve_folder_candidate(dir.clone(), true, true, |_| None),
            Some(dir.clone())
        );

        // Regular file falls back to its parent folder
        assert_eq!(
            resolve_folder_candidate(file.clone(), true, false, |_| None),
            Some(dir.clone())
        );

        // Symlink to folder preserves symlink path
        assert_eq!(
            resolve_folder_candidate(dir_link.clone(), true, false, |_| None),
            Some(dir_link.clone())
        );

        // Symlink to file falls back to symlink's parent when resolver returns None
        assert_eq!(
            resolve_folder_candidate(file_link.clone(), true, false, |_| None),
            Some(base.clone())
        );

        // Simulated Finder alias pointing to a directory resolves to target_dir
        let resolved = resolve_folder_candidate(alias_file.clone(), true, false, |p| {
            if p == alias_file {
                Some(target_dir.clone())
            } else {
                None
            }
        });
        assert_eq!(resolved, Some(target_dir.clone()));

        // Missing path returns None
        assert_eq!(
            resolve_folder_candidate(base.join("does_not_exist"), true, false, |_| None),
            None
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn dedup_paths_preserves_first_seen_order() {
        let deduped = dedup_paths(vec![
            PathBuf::from("/a"),
            PathBuf::from("/b"),
            PathBuf::from("/a"),
            PathBuf::from("/c"),
            PathBuf::from("/b"),
        ]);
        assert_eq!(
            deduped,
            vec![
                PathBuf::from("/a"),
                PathBuf::from("/b"),
                PathBuf::from("/c"),
            ]
        );
    }

    #[test]
    fn delegate_responds_to_service_selectors_with_expected_signature() {
        let cls = get_class();
        unsafe {
            let delegate: *mut Object = msg_send![cls, alloc];
            let delegate: *mut Object = msg_send![delegate, init];
            let delegate = StrongPtr::new(delegate);

            for sel in [
                sel!(newWezTermWindowAtFolder:userData:error:),
                sel!(newWezTermTabAtFolder:userData:error:),
            ] {
                let responds: BOOL = msg_send![*delegate, respondsToSelector: sel];
                assert_eq!(responds, YES);

                let sig: id = msg_send![*delegate, methodSignatureForSelector: sel];
                assert!(!sig.is_null());
                let nargs: usize = msg_send![sig, numberOfArguments];
                assert_eq!(nargs, 5);
                let err_arg_type: *const std::os::raw::c_char =
                    msg_send![sig, getArgumentTypeAtIndex: 4usize];
                let err_arg_type = std::ffi::CStr::from_ptr(err_arg_type).to_str().unwrap();
                assert_eq!(err_arg_type, "^@");
            }

            let responds_open: BOOL =
                msg_send![*delegate, respondsToSelector: sel!(application:openFile:)];
            assert_eq!(responds_open, YES);
        }
    }

    #[test]
    fn extract_folders_from_real_pasteboard_handles_file_urls_unicode_and_plain_text() {
        let base = std::env::temp_dir().join(format!(
            "wezterm_macos_pboard_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let unicode_dir = base.join("中文文件夹 with spaces");
        let file_parent = base.join("file_parent");
        let child_file = file_parent.join("sample.txt");
        fs::create_dir_all(&unicode_dir).unwrap();
        fs::create_dir_all(&file_parent).unwrap();
        fs::write(&child_file, b"ok").unwrap();

        unsafe {
            let pboard: id = msg_send![class!(NSPasteboard), pasteboardWithUniqueName];
            assert!(!pboard.is_null());

            // 1. File URLs (Finder NSServices format)
            let _: NSInteger = msg_send![pboard, clearContents];
            let url1: id = msg_send![
                class!(NSURL),
                fileURLWithPath: *nsstring(unicode_dir.to_str().unwrap())
            ];
            let url2: id = msg_send![
                class!(NSURL),
                fileURLWithPath: *nsstring(child_file.to_str().unwrap())
            ];
            let arr = NSArray::arrayWithObjects(nil, &[url1, url2]);
            let ok: BOOL = msg_send![pboard, writeObjects: arr];
            assert_eq!(ok, YES);

            let extracted = extract_folders_from_pasteboard(pboard);
            assert_eq!(extracted, vec![unicode_dir.clone(), file_parent.clone()]);

            // 2. Plain text path fallback
            let _: NSInteger = msg_send![pboard, clearContents];
            let plain = format!("\"{}\"", unicode_dir.to_str().unwrap());
            let ok: BOOL =
                msg_send![pboard, setString: *nsstring(&plain) forType: NSStringPboardType];
            assert_eq!(ok, YES);

            let extracted_text = extract_folders_from_pasteboard(pboard);
            assert_eq!(extracted_text, vec![unicode_dir.clone()]);

            let () = msg_send![pboard, releaseGlobally];
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn launch_state_external_open_suppresses_default_window_idempotently() {
        reset_launch_state();
        let fut = wait_for_default_window_launch();
        mark_external_open_received();
        // A late fallback timer firing afterwards must not flip the decision.
        resolve_launch_decision(true);
        assert_eq!(promise::spawn::block_on(fut).unwrap(), false);
        assert_eq!(
            promise::spawn::block_on(wait_for_default_window_launch()).unwrap(),
            false
        );
    }
}
