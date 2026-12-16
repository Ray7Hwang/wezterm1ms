//! The files view: the files of the active pane's working directory, as
//! the shell reports it with OSC 7, as a tree. Files are dragged out of it
//! as from the file manager, so they can be dropped on the terminal (which
//! pastes their quoted paths), a chat box in a browser or a folder; a
//! double click shows them in the file manager.

use super::git::{self, GitMap, GitStatus};
use super::icons::*;
use super::{reveal, Kit, SidebarItem};
use crate::termwindow::box_model::*;
use crate::termwindow::{UIItem, UIItemType};
use config::{t, tf, Dimension};
use mux::pane::CachePolicy;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use window::color::LinearRgba;
use window::{CursorIcon, MouseEvent, MouseEventKind as WMEK, MousePress, RectF, WindowOps};

/// Sizes in pixels at 96 dpi
const HEADER_HEIGHT: f32 = 36.;
const ROW_HEIGHT: f32 = 26.;
const INDENT: f32 = 16.;
const ICON: f32 = 16.;
const DRAG_THRESHOLD: f32 = 5.;

/// How long a directory listing is shown before it is read again
const LISTING_TTL: Duration = Duration::from_secs(2);
const MAX_ENTRIES: usize = 5000;
const DOUBLE_CLICK: Duration = Duration::from_millis(500);
/// How long the git status is shown before git is asked again
const GIT_TTL: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilesItem {
    /// The empty part of the panel
    Background,
    Header(HeaderButton),
    Row(usize),
    RowAction(usize, RowAction),
    /// Open macOS System Settings -> Full Disk Access
    OpenFullDiskAccess,
    /// Open macOS System Settings -> Files and Folders
    OpenFilesAndFolders,
    /// Reveal WezTerm.app in Finder
    RevealApp,
    /// Dismiss the one-time macOS permission tip card
    DismissPermissionTip,
    /// Clear cached permission denial and refresh
    RetryRoot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeaderButton {
    /// The name of the root directory: shows it in the file manager
    Root,
    Hidden,
    CollapseAll,
    Refresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowAction {
    /// Pastes the quoted path into the active pane
    Insert,
    /// Shows the file in the file manager
    Reveal,
}

struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
    hidden: bool,
}

struct Listing {
    read_at: Instant,
    entries: Vec<Entry>,
    error: Option<String>,
    permission_denied: bool,
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, Copy)]
enum RowKind {
    Entry,
    PermissionNotice,
}

#[derive(Hash)]
struct Row {
    path: PathBuf,
    name: String,
    depth: usize,
    is_dir: bool,
    expanded: bool,
    /// For a file, its own; for a folder, the most important of those
    /// of what is in it
    git: Option<GitStatus>,
    kind: RowKind,
}

/// The left button went down on a row: a click when it comes up close
/// by, a drag of the file when it moves away
struct Press {
    path: PathBuf,
    is_dir: bool,
    x: isize,
    y: isize,
}

pub(super) struct FilesView {
    show_hidden: bool,
    root: Option<PathBuf>,
    /// The expanded directories, by root, so that they stay expanded
    /// when another pane goes to the same directory
    expanded: HashMap<PathBuf, HashSet<PathBuf>>,
    listings: HashMap<PathBuf, Listing>,
    rows: Vec<Row>,
    message: Option<String>,
    root_permission_denied: bool,
    /// Whether the one-time macOS disk access tip was dismissed (loaded lazily
    /// from sidebar data dir).
    #[cfg(target_os = "macos")]
    permission_tip_dismissed: Option<bool>,
    /// True after clicking "Open Settings" or a denied subfolder row, so the
    /// card guides the user to tick/drag WezTerm.app and relaunch.
    #[cfg(target_os = "macos")]
    permission_guide_step2: bool,
    scroll: usize,
    /// How many rows fit in the panel, when it was last laid out
    page: usize,
    selected: Option<PathBuf>,
    hover_row: Option<usize>,
    press: Option<Press>,
    last_click: Option<(PathBuf, Instant)>,
    git: GitMap,
    /// What the git status was read for, and when
    git_read: Option<(PathBuf, Instant)>,
    git_pending: bool,
}

impl FilesView {
    pub fn new() -> Self {
        Self {
            show_hidden: false,
            root: None,
            expanded: HashMap::new(),
            listings: HashMap::new(),
            rows: vec![],
            message: None,
            root_permission_denied: false,
            #[cfg(target_os = "macos")]
            permission_tip_dismissed: None,
            #[cfg(target_os = "macos")]
            permission_guide_step2: false,
            scroll: 0,
            page: 0,
            selected: None,
            hover_row: None,
            press: None,
            last_click: None,
            git: GitMap::default(),
            git_read: None,
            git_pending: false,
        }
    }

    /// Forgets the row under the mouse; true if there was one
    pub fn clear_hover(&mut self) -> bool {
        self.hover_row.take().is_some()
    }

    pub fn hash_state<H: Hasher>(&self, hasher: &mut H) {
        self.show_hidden.hash(hasher);
        self.root.hash(hasher);
        self.rows.hash(hasher);
        self.message.hash(hasher);
        self.root_permission_denied.hash(hasher);
        #[cfg(target_os = "macos")]
        {
            self.permission_tip_dismissed.hash(hasher);
            self.permission_guide_step2.hash(hasher);
        }
        self.scroll.hash(hasher);
        self.selected.hash(hasher);
        self.hover_row.hash(hasher);
        self.git.branch.hash(hasher);
    }

    fn set_root(&mut self, root: Option<PathBuf>) {
        if root != self.root {
            self.root = root;
            self.git.branch = None;
            self.scroll = 0;
            self.hover_row = None;
            self.last_click = None;
        }
    }

    fn listing(&mut self, dir: &Path) -> &Listing {
        let stale = match self.listings.get(dir) {
            Some(listing) if listing.permission_denied => false,
            Some(listing) => listing.read_at.elapsed() > LISTING_TTL,
            None => true,
        };
        if stale {
            self.listings.insert(dir.to_path_buf(), read_listing(dir));
        }
        &self.listings[dir]
    }

    /// Lists the root and the expanded directories under it again,
    /// reading directories whose listing is out of date
    fn refresh_rows(&mut self) {
        self.rows.clear();
        self.message = None;
        self.root_permission_denied = false;
        let root = match self.root.clone() {
            Some(root) => root,
            None => {
                self.message = Some(t!("This pane doesn't report its folder", "這個窗格沒有報告工作目錄", "这个窗格没有报告工作目录").to_string());
                return;
            }
        };
        let (root_error, root_denied) = {
            let listing = self.listing(&root);
            (listing.error.clone(), listing.permission_denied)
        };
        if let Some(error) = root_error {
            self.root_permission_denied = root_denied;
            if !(cfg!(target_os = "macos") && root_denied) {
                self.message = Some(error);
            }
            return;
        }
        let expanded = self.expanded.get(&root).cloned().unwrap_or_default();
        let mut rows = vec![];
        self.add_rows(&root, 0, &expanded, &mut rows);
        if rows.is_empty() {
            self.message = Some(t!("Empty folder", "空資料夾", "空文件夹").to_string());
        }
        self.rows = rows;
        // Drop the listings of directories no longer shown
        let shown: HashSet<PathBuf> = std::iter::once(root)
            .chain(expanded.into_iter())
            .collect();
        self.listings.retain(|dir, _| shown.contains(dir));
    }

    fn add_rows(
        &mut self,
        dir: &Path,
        depth: usize,
        expanded: &HashSet<PathBuf>,
        rows: &mut Vec<Row>,
    ) {
        let show_hidden = self.show_hidden;
        let entries: Vec<(String, PathBuf, bool)> = self
            .listing(dir)
            .entries
            .iter()
            .filter(|e| show_hidden || !e.hidden)
            .map(|e| (e.name.clone(), e.path.clone(), e.is_dir))
            .collect();
        for (name, path, is_dir) in entries {
            let is_expanded = is_dir && expanded.contains(&path);
            let git = if is_dir {
                self.git.dir(&path)
            } else {
                self.git.file(&path)
            };
            rows.push(Row {
                path: path.clone(),
                name,
                depth,
                is_dir,
                expanded: is_expanded,
                git,
                kind: RowKind::Entry,
            });
            if is_expanded {
                if self.listing(&path).permission_denied {
                    rows.push(Row {
                        path: path.clone(),
                        name: if cfg!(target_os = "macos") {
                            t!(
                                "No access · Enable Full Disk Access",
                                "無取用權限 · 點此開啟完整磁碟取用權",
                                "无访问权限 · 点此开启完全磁盘访问"
                            )
                            .to_string()
                        } else {
                            t!("Permission denied", "無取用權限", "无访问权限").to_string()
                        },
                        depth: depth + 1,
                        is_dir: false,
                        expanded: false,
                        git: None,
                        kind: RowKind::PermissionNotice,
                    });
                } else {
                    self.add_rows(&path, depth + 1, expanded, rows);
                }
            }
        }
    }

    fn toggle_expanded(&mut self, path: &Path) {
        if let Some(root) = self.root.clone() {
            let set = self.expanded.entry(root).or_default();
            if !set.remove(path) {
                set.insert(path.to_path_buf());
                // Allow retrying a folder the user previously denied if they
                // explicitly click it again.
                if self
                    .listings
                    .get(path)
                    .map_or(false, |l| l.permission_denied)
                {
                    self.listings.remove(path);
                }
            }
        }
    }

    /// Whether git should be asked again
    fn git_due(&self) -> bool {
        if self.git_pending {
            return false;
        }
        match (&self.root, &self.git_read) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(root), Some((read_root, at))) => read_root != root || at.elapsed() > GIT_TTL,
        }
    }

    fn max_scroll(&self) -> usize {
        self.rows.len().saturating_sub(self.page)
    }
}

fn symlink_is_dir_without_tcc(dir: &Path, path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        if let Ok(target) = std::fs::read_link(path) {
            let resolved = if target.is_absolute() {
                target
            } else {
                dir.join(target)
            };
            if git::crosses_into_tcc_zone(dir, &resolved) {
                // Don't stat() into a macOS TCC-protected folder just to draw
                // a folder icon while passively listing `dir`.
                return false;
            }
        }
    }
    let _ = dir;
    path.is_dir()
}

fn read_listing(dir: &Path) -> Listing {
    let mut entries = vec![];
    let mut error = None;
    let mut permission_denied = false;
    match std::fs::read_dir(dir) {
        Ok(iter) => {
            for entry in iter.flatten().take(MAX_ENTRIES) {
                let name = entry.file_name().to_string_lossy().to_string();
                let path = entry.path();
                let is_dir = match entry.file_type().ok() {
                    Some(t) if t.is_symlink() => symlink_is_dir_without_tcc(dir, &path),
                    Some(t) => t.is_dir(),
                    None => false,
                };
                let hidden = name.starts_with('.') || is_hidden_by_attributes(&entry);
                entries.push(Entry {
                    name,
                    path,
                    is_dir,
                    hidden,
                });
            }
            entries.sort_by(|a, b| {
                b.is_dir
                    .cmp(&a.is_dir)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
        }
        Err(err) => {
            permission_denied = err.kind() == std::io::ErrorKind::PermissionDenied;
            error = Some(tf!("Cannot read {}: {}", "讀不了 {}：{}", "读不了 {}：{}", dir.display(), err));
        }
    }
    Listing {
        read_at: Instant::now(),
        entries,
        error,
        permission_denied,
    }
}

#[cfg(windows)]
fn is_hidden_by_attributes(entry: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
    entry
        .metadata()
        .map(|m| m.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0)
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn is_hidden_by_attributes(_entry: &std::fs::DirEntry) -> bool {
    false
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// The local path in the path of a file:// URL from OSC 7. On Windows the
/// shells send `/D:/dir` or, from MSYS2 without cygpath, `/d/dir`; the
/// host part, the computer's name, is left out on purpose, as it would
/// make a UNC path of it.
fn path_from_url_path(path: &str) -> Option<PathBuf> {
    let path = percent_decode(path);
    if cfg!(windows) {
        let b = path.as_bytes();
        let is_drive = |c: u8| c.is_ascii_alphabetic();
        let path = if b.len() >= 3 && b[0] == b'/' && is_drive(b[1]) && b[2] == b':' {
            path[1..].to_string()
        } else if b.len() >= 2 && b[0] == b'/' && is_drive(b[1]) && (b.len() == 2 || b[2] == b'/')
        {
            format!(
                "{}:/{}",
                (b[1] as char).to_ascii_uppercase(),
                &path[2..].trim_start_matches('/')
            )
        } else {
            // No drive: a WSL or remote path such as /home/u, which isn't
            // \home\u on the drive WezTerm happens to be on
            return None;
        };
        let path = path.replace('/', "\\");
        // "D:" alone is the current directory of D:, not its root
        let path = if path.len() == 2 {
            format!("{path}\\")
        } else {
            path
        };
        Some(PathBuf::from(path))
    } else {
        Some(PathBuf::from(path))
    }
}

/// Whether the host of an OSC 7 URL is this computer: no host, localhost,
/// or its name, with or without a domain (`mac.local`), in any case. The
/// directory of a shell on another computer, over ssh, is no directory
/// here.
fn is_local_host(host: Option<&str>) -> bool {
    let host = match host {
        Some(host) if !host.is_empty() => host.to_ascii_lowercase(),
        _ => return true,
    };
    if host == "localhost" || host == "127.0.0.1" || host == "::1" {
        return true;
    }
    let first = |name: &str| name.split('.').next().unwrap_or("").to_string();
    match hostname::get() {
        Ok(me) => first(&me.to_string_lossy().to_ascii_lowercase()) == first(&host),
        // Can't tell: as before
        Err(_) => true,
    }
}

#[cfg(target_os = "macos")]
const PERMISSION_TIP_MARKER: &str = "macos-disk-access-hint-dismissed";

/// Opens macOS System Settings directly to Privacy & Security ->
/// Full Disk Access (or Files and Folders).
#[cfg(target_os = "macos")]
fn open_macos_privacy_settings(full_disk: bool) {
    let url = if full_disk {
        "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"
    } else {
        "x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders"
    };
    match std::process::Command::new("/usr/bin/open").arg(url).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(err) => log::error!("opening macOS privacy settings {url}: {err:#}"),
    }
}

/// Walks ancestors of the running executable to locate the enclosing `.app`
/// bundle (e.g. `.../WezTerm.app/Contents/MacOS/wezterm-gui` -> `.../WezTerm.app`).
fn macos_app_bundle_for_exe(exe: &Path) -> Option<PathBuf> {
    for ancestor in exe.ancestors() {
        let is_app = ancestor
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("app"))
            .unwrap_or(false);
        if is_app {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn reveal_macos_app_bundle() {
    let target = std::env::current_exe()
        .ok()
        .and_then(|exe| macos_app_bundle_for_exe(&exe))
        .or_else(|| {
            let default_app = PathBuf::from("/Applications/WezTerm.app");
            default_app.exists().then_some(default_app)
        })
        .or_else(|| std::env::current_exe().ok());
    if let Some(path) = target {
        reveal(path);
    }
}

fn item(files_item: FilesItem) -> UIItemType {
    UIItemType::Sidebar(SidebarItem::Files(files_item))
}

impl crate::TermWindow {
    fn files_view_root(&self) -> Option<PathBuf> {
        let pane = self.get_active_pane_no_overlay()?;
        let url = pane.get_current_working_dir(CachePolicy::AllowStale)?;
        if url.scheme() != "file" || !is_local_host(url.host_str()) {
            return None;
        }
        path_from_url_path(url.path())
    }

    /// Follows the active pane's directory, and reads what changed
    pub(super) fn files_view_refresh(&mut self) {
        let root = self.files_view_root();
        #[cfg(target_os = "macos")]
        let tip_marker = super::store::data_dir(&self.config).join(PERMISSION_TIP_MARKER);
        let files = &mut self.file_sidebar.files;
        #[cfg(target_os = "macos")]
        if files.permission_tip_dismissed.is_none() {
            files.permission_tip_dismissed = Some(tip_marker.exists());
        }
        files.set_root(root);
        files.refresh_rows();
        if files.git_due() {
            self.files_view_read_git();
        }
    }

    /// Runs git on another thread; the window paints again when its
    /// answer is in
    fn files_view_read_git(&mut self) {
        let window = match self.window.clone() {
            Some(window) => window,
            None => return,
        };
        let files = &mut self.file_sidebar.files;
        let root = match files.root.clone() {
            Some(root) => root,
            None => return,
        };
        files.git_pending = true;
        promise::spawn::spawn(async move {
            let dir = root.clone();
            let map = promise::spawn::spawn_into_new_thread(move || Ok(git::read(&dir)))
                .await
                .unwrap_or_default();
            window.notify(crate::termwindow::TermWindowNotif::Apply(Box::new(
                move |term_window| {
                    let files = &mut term_window.file_sidebar.files;
                    files.git = map;
                    files.git_read = Some((root, Instant::now()));
                    files.git_pending = false;
                    if let Some(window) = term_window.window.as_ref() {
                        window.invalidate();
                    }
                },
            )));
        })
        .detach();
    }

    /// Draws a rounded permission guidance card inside the files panel and
    /// returns the y coordinate below it (including spacing before rows).
    #[cfg(target_os = "macos")]
    #[allow(clippy::too_many_arguments)]
    fn draw_files_permission_card(
        &self,
        kit: &Kit,
        area: RectF,
        top_y: f32,
        title: &str,
        body: &str,
        buttons: &[(&str, bool, bool, FilesItem)],
        out: &mut Vec<ComputedElement>,
    ) -> anyhow::Result<f32> {
        let colors = &kit.colors;
        let small = kit.small();
        let card_small = small.on_hover();
        let inset = kit.px(10.);
        let card_x = area.min_x() + inset;
        let card_w = (area.width() - 2. * inset).max(0.);
        let pad_x = kit.px(10.);
        let pad_y = kit.px(9.);
        let inner_w = (card_w - 2. * pad_x).max(0.);
        if inner_w < kit.px(40.) {
            return Ok(top_y);
        }

        let title_h = (kit.cell_height() + kit.px(2.)).round();
        let small_line = (small.cell_height() + kit.px(3.)).round();
        let btn_h = kit.px(25.).max(small.cell_height() + kit.px(8.)).round();
        let btn_gap = kit.px(6.);

        let wrapped = self
            .window
            .as_ref()
            .map(|w| super::ai::wrap(&small.font, w, body, inner_w));
        let body_lines: Vec<&str> = match &wrapped {
            Some(w) if !w.lines.is_empty() => {
                w.lines.iter().map(|l| &body[l.start..l.end]).collect()
            }
            _ => vec![body],
        };

        let mut laid_buttons: Vec<(f32, f32, f32, usize)> = Vec::with_capacity(buttons.len());
        let mut bx = 0.0f32;
        let mut by = 0.0f32;
        for (i, &(label, _, _, _)) in buttons.iter().enumerate() {
            let w = (self.sidebar_measure(&small, label) + small.px(24.) + 2.).min(inner_w);
            if bx > 0. && bx + w > inner_w + 1. {
                bx = 0.;
                by += btn_h + btn_gap;
            }
            laid_buttons.push((bx, by, w, i));
            bx += w + btn_gap;
        }
        let buttons_h = if laid_buttons.is_empty() {
            0.
        } else {
            by + btn_h
        };

        let fixed_h = pad_y
            + title_h
            + kit.px(3.)
            + if buttons_h > 0. {
                kit.px(8.) + buttons_h
            } else {
                0.
            }
            + pad_y;
        let avail_h = (area.max_y() - top_y - kit.px(6.)).max(0.);
        if avail_h < fixed_h + small_line {
            return Ok(top_y);
        }
        let max_lines = (((avail_h - fixed_h) / small_line).floor() as usize).max(1);
        let shown_lines = body_lines.len().min(max_lines);
        let card_h = fixed_h + shown_lines as f32 * small_line;

        let card_rect = euclid::rect(card_x, top_y, card_w, card_h);
        let radius = kit.px(super::RADIUS);
        out.push(kit.layout(
            self,
            &super::field::rounded(kit, &card_rect, colors.edge, radius)
                .item_type(item(FilesItem::Background)),
            card_rect,
        )?);
        let inner_rect = card_rect.inflate(-1., -1.);
        out.push(kit.layout(
            self,
            &super::field::rounded(kit, &inner_rect, colors.hover, (radius - 1.).max(0.))
                .item_type(item(FilesItem::Background)),
            inner_rect,
        )?);

        let mut y = top_y + pad_y;
        out.push(kit.text(
            self,
            title,
            colors.bright,
            card_x + pad_x,
            y,
            inner_w,
            title_h,
        )?);
        y += title_h + kit.px(3.);

        for line in body_lines.iter().take(shown_lines) {
            out.push(small.text(
                self,
                line,
                colors.dim,
                card_x + pad_x,
                y,
                inner_w + kit.px(2.),
                small_line,
            )?);
            y += small_line;
        }

        if !laid_buttons.is_empty() {
            y += kit.px(8.);
            for (rel_x, rel_y, w, i) in laid_buttons {
                let (label, primary, plain, files_item) = buttons[i];
                let which = item(files_item);
                let element = if plain {
                    self.sidebar_text_button(&card_small, label, btn_h, which)
                } else {
                    self.sidebar_button(&card_small, label, primary, false, btn_h, w, which)
                };
                out.push(card_small.layout(
                    self,
                    &element,
                    card_small.pill_rect(card_x + pad_x + rel_x, y + rel_y, w, btn_h),
                )?);
            }
        }

        Ok(top_y + card_h + kit.px(8.))
    }

    pub(super) fn build_files_view(
        &mut self,
        kit: &Kit,
        area: RectF,
    ) -> anyhow::Result<Vec<ComputedElement>> {
        let colors = &kit.colors;
        let cell_height = kit.cell_height();
        let row_height = kit.px(ROW_HEIGHT).max(cell_height + kit.px(6.));
        let header_height = kit.px(HEADER_HEIGHT).max(cell_height + kit.px(12.));
        let icon = kit.px(ICON).min(cell_height);
        let text_top = |height: f32| ((height - cell_height) / 2.).floor().max(0.);
        let mut out = vec![];

        // The whole area, under the rest: the wheel scrolls anywhere
        out.push(kit.layout(
            self,
            &kit.block(&area, LinearRgba::TRANSPARENT, None)
                .item_type(item(FilesItem::Background)),
            area,
        )?);

        // ---- The header: the root's name, and buttons on the right
        let files = &self.file_sidebar.files;
        let header_buttons = [
            (
                if files.show_hidden { EYE } else { EYE_OFF },
                HeaderButton::Hidden,
            ),
            (COLLAPSE_ALL, HeaderButton::CollapseAll),
            (REFRESH, HeaderButton::Refresh),
        ];
        let button = kit.px(26.);
        let gap = kit.px(2.);
        let buttons_width =
            header_buttons.len() as f32 * button + (header_buttons.len() - 1) as f32 * gap;
        let margin = kit.px(12.);
        let root_name = match &files.root {
            Some(root) => root
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| root.display().to_string()),
            None => String::new(),
        };
        // The name, with the branch after it in small print; the name goes
        // first when there is little room
        let branch = files.git.branch.clone().unwrap_or_default();
        let name_left = area.min_x() + kit.px(16.);
        let name_room = (area.max_x() - margin - buttons_width - kit.px(8.) - name_left).max(0.);
        let name_width = self.sidebar_measure(kit, &root_name).min(name_room);
        let target = euclid::rect(area.min_x(), area.min_y(), name_room + kit.px(16.), header_height);
        out.push(kit.layout(
            self,
            &kit.block(&target, LinearRgba::TRANSPARENT, None)
                .item_type(item(FilesItem::Header(HeaderButton::Root))),
            target,
        )?);
        out.push(kit.text(
            self,
            &root_name,
            colors.bright,
            name_left,
            area.min_y(),
            name_width,
            header_height,
        )?);
        let branch_room = name_room - name_width - kit.px(8.);
        if !branch.is_empty() && branch_room > kit.px(24.) {
            out.push(kit.small().text(
                self,
                &branch,
                colors.dim,
                name_left + name_width + kit.px(8.),
                area.min_y() + kit.px(0.5),
                branch_room,
                header_height,
            )?);
        }
        let mut x = area.max_x() - margin - buttons_width;
        let button_y = area.min_y() + ((header_height - button) / 2.).round();
        for (poly, which) in header_buttons {
            out.push(kit.layout(
                self,
                &kit.button(
                    poly,
                    button,
                    kit.px(16.),
                    colors.icon,
                    false,
                    SidebarItem::Files(FilesItem::Header(which)),
                ),
                euclid::rect(x, button_y, button, button),
            )?);
            x += button + gap;
        }

        // ---- Optional macOS permission guide / permission-denied card
        let mut rows_top = area.min_y() + header_height;
        #[cfg(target_os = "macos")]
        {
            let files = &self.file_sidebar.files;
            let root_denied = files.root_permission_denied;
            let has_root = files.root.is_some();
            let step2 = files.permission_guide_step2;
            let dismissed = files.permission_tip_dismissed == Some(true);
            if root_denied {
                let title = tf!(
                    "Cannot access \"{}\"",
                    "無法取用「{}」",
                    "无法访问「{}」",
                    root_name
                );
                let body = if step2 {
                    t!(
                        "Full Disk Access opened: enable WezTerm (click \"Reveal App\" to drag WezTerm.app in, or click \"+\"), then choose \"Quit & Reopen\" when macOS prompts.",
                        "已開啟「完整磁碟取用權」：開啟 WezTerm（若未列出可點「定位程式」拖入 WezTerm.app，或點「+」加入），接著點「結束並重新開啟」即生效。",
                        "已打开「完全磁盘访问权限」：开启 WezTerm（若未列出可点「定位应用」拖入 WezTerm.app，或点「+」添加），随后点「退出并重新打开」即生效。"
                    )
                } else {
                    t!(
                        "macOS blocked access to this folder (or it was denied earlier), which also breaks Tab completion in the shell. Enable Full Disk Access once to allow all folders without per-folder prompts.",
                        "macOS 未授予此目錄權限（或之前選擇了「不允許」），終端裡的 cd / Tab 補全也會受影響。開啟一次「完整磁碟取用權」即可存取所有目錄，無需逐個彈窗。",
                        "macOS 未授予此目录权限（或之前选择了“不允许”），终端里的 cd / Tab 补全也会受影响。开启一次「完全磁盘访问权限」即可访问所有目录，无需逐个弹窗。"
                    )
                };
                let buttons = [
                    (
                        t!("Full Disk Access", "完整磁碟取用權", "完全磁盘访问"),
                        true,
                        false,
                        FilesItem::OpenFullDiskAccess,
                    ),
                    (
                        t!("Files & Folders", "檔案與資料夾", "文件与文件夹"),
                        false,
                        false,
                        FilesItem::OpenFilesAndFolders,
                    ),
                    (
                        t!("Reveal App", "定位程式", "定位应用"),
                        false,
                        false,
                        FilesItem::RevealApp,
                    ),
                    (
                        t!("Retry", "重試", "重试"),
                        false,
                        true,
                        FilesItem::RetryRoot,
                    ),
                ];
                rows_top = self.draw_files_permission_card(
                    kit,
                    area,
                    rows_top + kit.px(2.),
                    &title,
                    body,
                    &buttons,
                    &mut out,
                )?;
            } else if step2 {
                let title = t!(
                    "Enable WezTerm in System Settings",
                    "請在系統設定中開啟 WezTerm",
                    "请在系统设置中开启 WezTerm"
                );
                let body = t!(
                    "Turn on WezTerm in Full Disk Access (click \"Reveal App\" to drag WezTerm.app in, or click \"+\"), then choose \"Quit & Reopen\" when macOS prompts.",
                    "在「完整磁碟取用權」中開啟 WezTerm（若未列出可點「定位程式」拖入 WezTerm.app，或點「+」加入），接著點「結束並重新開啟」即生效。",
                    "在「完全磁盘访问权限」中开启 WezTerm（若未列出可点「定位应用」拖入 WezTerm.app，或点「+」添加），随后点「退出并重新打开」即生效。"
                );
                let buttons = [
                    (
                        t!("Reveal App", "定位程式", "定位应用"),
                        true,
                        false,
                        FilesItem::RevealApp,
                    ),
                    (
                        t!("Open Again", "重新開啟", "重新打开"),
                        false,
                        false,
                        FilesItem::OpenFullDiskAccess,
                    ),
                    (
                        t!("Done", "完成", "完成"),
                        false,
                        true,
                        FilesItem::DismissPermissionTip,
                    ),
                ];
                rows_top = self.draw_files_permission_card(
                    kit,
                    area,
                    rows_top + kit.px(2.),
                    title,
                    body,
                    &buttons,
                    &mut out,
                )?;
            } else if has_root && !dismissed {
                let title = t!("Folder access", "目錄取用權限", "目录访问权限");
                let body = t!(
                    "Enable Full Disk Access once so cd, Tab completion, and the sidebar can open Documents, Desktop, and Downloads without per-folder prompts.",
                    "開啟一次「完整磁碟取用權」，終端的 cd / Tab 補全與側邊欄即可順暢存取文件、桌面與下載，無需逐個彈窗。",
                    "开启一次「完全磁盘访问权限」，终端的 cd / Tab 补全与侧边栏即可顺畅访问文稿、桌面和下载，无需逐个弹窗。"
                );
                let buttons = [
                    (
                        t!("Open Settings", "前往授權", "前往授权"),
                        true,
                        false,
                        FilesItem::OpenFullDiskAccess,
                    ),
                    (
                        t!("Dismiss", "不再提示", "不再提示"),
                        false,
                        true,
                        FilesItem::DismissPermissionTip,
                    ),
                ];
                rows_top = self.draw_files_permission_card(
                    kit,
                    area,
                    rows_top + kit.px(2.),
                    title,
                    body,
                    &buttons,
                    &mut out,
                )?;
            }
        }

        // ---- The rows
        let rows_height = (area.max_y() - rows_top - kit.px(4.)).max(0.);
        let page = (rows_height / row_height).floor() as usize;
        let files = &mut self.file_sidebar.files;
        files.page = page;
        files.scroll = files.scroll.min(files.max_scroll());
        let files = &self.file_sidebar.files;

        if let Some(message) = files.message.clone() {
            let mut element = Element::new(&kit.font, ElementContent::Text(message))
                .display(DisplayType::Block)
                .max_width(Some(Dimension::Pixels(area.width())))
                .padding(BoxDimension {
                    left: Dimension::Pixels(margin + kit.px(4.)),
                    top: Dimension::Pixels(text_top(row_height)),
                    ..BoxDimension::default()
                })
                .colors(ElementColors {
                    border: BorderColor::default(),
                    bg: LinearRgba::TRANSPARENT.into(),
                    text: colors.dim.into(),
                });
            element.ellipsis = true;
            out.push(kit.layout(
                self,
                &element,
                euclid::rect(area.min_x(), rows_top, area.width(), row_height),
            )?);
        }

        let actions = [(TERMINAL, RowAction::Insert), (REVEAL, RowAction::Reveal)];
        let action_size = (row_height - kit.px(4.)).round();
        let action_kit = kit.on_hover();
        let inner_gap = kit.px(6.);
        let first = files.scroll;
        let last = (first + page).min(files.rows.len());
        // Rows are inset, so that their rounded backgrounds float
        let inset = kit.px(8.);
        for idx in first..last {
            let row = &files.rows[idx];
            let y = rows_top + (idx - first) as f32 * row_height;
            let rect = euclid::rect(
                area.min_x() + inset,
                y,
                area.width() - 2. * inset,
                row_height,
            );
            let is_notice = row.kind == RowKind::PermissionNotice;
            let selected = !is_notice && files.selected.as_ref() == Some(&row.path);
            let hovered = !is_notice && files.hover_row == Some(idx);
            let indent = kit.px(4.) + row.depth as f32 * kit.px(INDENT);

            let chevron = kit
                .icon(
                    if !row.is_dir {
                        NONE
                    } else if row.expanded {
                        CHEVRON_DOWN
                    } else {
                        CHEVRON_RIGHT
                    },
                    icon,
                    colors.dim,
                )
                .padding(BoxDimension {
                    right: Dimension::Pixels(kit.px(4.)),
                    ..BoxDimension::default()
                });
            // All in one quiet color: what git says of the file is the only
            // color in the list
            let poly = if is_notice {
                if cfg!(target_os = "macos") {
                    SETTINGS
                } else {
                    DISMISS
                }
            } else if row.is_dir {
                FILES_VIEW
            } else {
                FILE
            };
            let color = if is_notice && cfg!(target_os = "macos") {
                colors.accent
            } else {
                colors.dim
            };
            let file_icon = kit.icon(poly, icon, color).padding(BoxDimension {
                right: Dimension::Pixels(inner_gap),
                ..BoxDimension::default()
            });
            let git_color = row.git.map(|g| colors.ansi[g.color_index()]);
            let badge = kit.px(20.);
            let reserved_right = if hovered {
                action_size * actions.len() as f32 + kit.px(6.)
            } else if row.git.is_some() {
                badge + kit.px(4.)
            } else {
                kit.px(4.)
            };
            let name_width = (rect.width()
                - indent
                - icon * 2.
                - kit.px(4.)
                - inner_gap
                - reserved_right)
                .max(0.);
            let text_color = if is_notice {
                if cfg!(target_os = "macos") {
                    colors.accent
                } else {
                    colors.dim
                }
            } else {
                git_color.unwrap_or(if selected { colors.bright } else { colors.text })
            };
            let mut name = Element::new(&kit.font, ElementContent::Text(row.name.clone()))
                .max_width(Some(Dimension::Pixels(name_width)))
                .vertical_align(VerticalAlign::Middle)
                .colors(ElementColors {
                    border: BorderColor::default(),
                    bg: LinearRgba::TRANSPARENT.into(),
                    text: text_color.into(),
                });
            name.ellipsis = true;

            let bg = if selected {
                colors.selected
            } else {
                LinearRgba::TRANSPARENT
            };
            let hover_bg = if selected {
                colors.selected
            } else {
                colors.hover
            };
            let mut row_colors = ElementColors {
                border: BorderColor::default(),
                bg: bg.into(),
                text: colors.text.into(),
            };
            let mut hover_colors = ElementColors {
                border: BorderColor::default(),
                bg: hover_bg.into(),
                text: colors.bright.into(),
            };
            super::border_follows_bg(&mut row_colors);
            super::border_follows_bg(&mut hover_colors);
            let mut row_element = Element::new(
                &kit.font,
                ElementContent::Children(vec![chevron, file_icon, name]),
            )
            .display(DisplayType::Block)
            .min_width(Some(Dimension::Pixels(rect.width() - 2.)))
            .min_height(Some(Dimension::Pixels(row_height - 2.)))
            .border(BoxDimension::new(Dimension::Pixels(1.)))
            .padding(BoxDimension {
                left: Dimension::Pixels(indent),
                top: Dimension::Pixels(((row_height - 2. - icon.max(cell_height)) / 2.).floor()),
                ..BoxDimension::default()
            })
            .colors(row_colors)
            .hover_colors(Some(hover_colors))
            .item_type(item(FilesItem::Row(idx)));
            row_element.border_corners =
                Some(super::rounded_corners(Dimension::Pixels(kit.px(super::RADIUS))));
            out.push(kit.layout(self, &row_element, rect)?);

            if let (false, Some(status), Some(color)) = (hovered, row.git, git_color) {
                let badge_rect = euclid::rect(
                    rect.max_x() - kit.px(4.) - badge,
                    y,
                    badge,
                    row_height,
                );
                let element = if row.is_dir {
                    let dot = kit.px(6.);
                    kit.icon(DOT, dot, color).padding(BoxDimension {
                        left: Dimension::Pixels(((badge - dot) / 2.).floor()),
                        top: Dimension::Pixels(((row_height - dot) / 2.).floor() + kit.px(2.)),
                        ..BoxDimension::default()
                    })
                } else {
                    Element::new(&kit.font, ElementContent::Text(status.letter().to_string()))
                        .display(DisplayType::Block)
                        .min_width(Some(Dimension::Pixels(badge)))
                        .padding(BoxDimension {
                            left: Dimension::Pixels(kit.px(5.)),
                            top: Dimension::Pixels(text_top(row_height) + kit.px(2.)),
                            ..BoxDimension::default()
                        })
                        .colors(ElementColors {
                            border: BorderColor::default(),
                            bg: LinearRgba::TRANSPARENT.into(),
                            text: color.into(),
                        })
                };
                out.push(kit.layout(self, &element, badge_rect)?);
            }

            if hovered {
                let mut x = rect.max_x() - kit.px(4.) - action_size * actions.len() as f32;
                let action_y = y + ((row_height - action_size) / 2.).round();
                for (poly, action) in actions {
                    out.push(kit.layout(
                        self,
                        &action_kit.button(
                            poly,
                            action_size,
                            kit.px(14.),
                            colors.icon,
                            false,
                            SidebarItem::Files(FilesItem::RowAction(idx, action)),
                        ),
                        euclid::rect(x, action_y, action_size, action_size),
                    )?);
                    x += action_size;
                }
            }
        }

        Ok(out)
    }

    pub(super) fn mouse_event_files_view(
        &mut self,
        ui_item: UIItem,
        files_item: FilesItem,
        event: MouseEvent,
        context: &dyn WindowOps,
    ) {
        let files = &mut self.file_sidebar.files;
        match event.kind {
            WMEK::Move => {
                let hover_row = match files_item {
                    FilesItem::Row(idx) | FilesItem::RowAction(idx, _)
                        if files
                            .rows
                            .get(idx)
                            .map_or(false, |r| r.kind == RowKind::Entry) =>
                    {
                        Some(idx)
                    }
                    _ => None,
                };
                if hover_row != files.hover_row {
                    files.hover_row = hover_row;
                    context.invalidate();
                }
                context.set_cursor(Some(CursorIcon::Default));
            }
            WMEK::VertScrollLines(amount) => {
                let lines = 3 * amount.unsigned_abs() as usize;
                files.scroll = if amount > 0 {
                    files.scroll.saturating_sub(lines)
                } else {
                    (files.scroll + lines).min(files.max_scroll())
                };
                files.hover_row = None;
                context.invalidate();
            }
            WMEK::Press(MousePress::Left) => {
                match files_item {
                    FilesItem::Row(idx) => {
                        if let Some(row) = files.rows.get(idx) {
                            if row.kind == RowKind::PermissionNotice {
                                #[cfg(target_os = "macos")]
                                {
                                    open_macos_privacy_settings(true);
                                    files.permission_guide_step2 = true;
                                }
                            } else {
                                files.selected = Some(row.path.clone());
                                files.press = Some(Press {
                                    path: row.path.clone(),
                                    is_dir: row.is_dir,
                                    x: event.coords.x,
                                    y: event.coords.y,
                                });
                                self.dragging = Some((ui_item, event.clone()));
                            }
                        }
                    }
                    FilesItem::Header(HeaderButton::Root) => {
                        if let Some(root) = files.root.clone() {
                            reveal(root);
                        }
                    }
                    FilesItem::Header(HeaderButton::Hidden) => {
                        files.show_hidden = !files.show_hidden;
                    }
                    FilesItem::Header(HeaderButton::CollapseAll) => {
                        if let Some(root) = &files.root {
                            files.expanded.remove(root);
                        }
                        files.scroll = 0;
                    }
                    FilesItem::Header(HeaderButton::Refresh) | FilesItem::RetryRoot => {
                        files.listings.clear();
                        files.git_read = None;
                    }
                    FilesItem::RowAction(idx, action) => {
                        if let Some(path) = files
                            .rows
                            .get(idx)
                            .filter(|r| r.kind == RowKind::Entry)
                            .map(|r| r.path.clone())
                        {
                            files.selected = Some(path.clone());
                            match action {
                                RowAction::Insert => self.paste_paths_into_active_pane(&[path]),
                                RowAction::Reveal => reveal(path),
                            }
                        }
                    }
                    FilesItem::OpenFullDiskAccess => {
                        #[cfg(target_os = "macos")]
                        {
                            open_macos_privacy_settings(true);
                            files.permission_guide_step2 = true;
                        }
                    }
                    FilesItem::OpenFilesAndFolders => {
                        #[cfg(target_os = "macos")]
                        {
                            open_macos_privacy_settings(false);
                        }
                    }
                    FilesItem::RevealApp => {
                        #[cfg(target_os = "macos")]
                        {
                            reveal_macos_app_bundle();
                        }
                    }
                    FilesItem::DismissPermissionTip => {
                        #[cfg(target_os = "macos")]
                        {
                            files.permission_tip_dismissed = Some(true);
                            files.permission_guide_step2 = false;
                            let marker = super::store::data_dir(&self.config)
                                .join(PERMISSION_TIP_MARKER);
                            if let Some(dir) = marker.parent() {
                                let _ = std::fs::create_dir_all(dir);
                            }
                            let _ = std::fs::write(&marker, "1\n");
                        }
                    }
                    FilesItem::Background => {}
                }
                context.invalidate();
            }
            _ => {}
        }
    }

    /// The mouse moved with the left button down after it went down on a
    /// row: past a few pixels, the file is dragged out
    pub(super) fn drag_files_view(
        &mut self,
        ui_item: UIItem,
        start_event: MouseEvent,
        event: MouseEvent,
        context: &dyn WindowOps,
    ) {
        let scale = self.dimensions.dpi as f32 / 96.;
        let press = match &self.file_sidebar.files.press {
            Some(press) => press,
            None => return,
        };
        let dx = (event.coords.x - press.x) as f32;
        let dy = (event.coords.y - press.y) as f32;
        if dx.hypot(dy) < DRAG_THRESHOLD * scale {
            self.dragging = Some((ui_item, start_event));
            return;
        }
        let path = press.path.clone();
        self.file_sidebar.files.press = None;
        self.file_sidebar_drag_started(context);
        context.start_file_drag(vec![path]);
    }

    /// The left button came up after it went down on a row
    pub(super) fn files_view_released(&mut self, context: &dyn WindowOps) {
        let files = &mut self.file_sidebar.files;
        let Press { path, is_dir, .. } = match files.press.take() {
            Some(press) => press,
            None => return,
        };
        let double = matches!(
            &files.last_click,
            Some((last, at)) if *last == path && at.elapsed() < DOUBLE_CLICK
        );
        if is_dir {
            files.toggle_expanded(&path);
        }
        if double {
            files.last_click = None;
            reveal(path);
        } else {
            files.last_click = Some((path, Instant::now()));
        }
        context.invalidate();
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn osc7_paths() {
        assert_eq!(
            path_from_url_path("/D:/Projects/a%20b").unwrap(),
            PathBuf::from("D:\\Projects\\a b")
        );
        assert_eq!(
            path_from_url_path("/d/Projects").unwrap(),
            PathBuf::from("D:\\Projects")
        );
        assert_eq!(path_from_url_path("/C:/").unwrap(), PathBuf::from("C:\\"));
        assert_eq!(path_from_url_path("/c").unwrap(), PathBuf::from("C:\\"));
        assert_eq!(
            path_from_url_path("/D:/%E4%B8%AD%E6%96%87").unwrap(),
            PathBuf::from("D:\\中文")
        );
        assert_eq!(path_from_url_path("/home/u"), None);
    }

    #[test]
    fn osc7_hosts() {
        let me = hostname::get().unwrap().to_string_lossy().to_string();
        assert!(is_local_host(None));
        assert!(is_local_host(Some("")));
        assert!(is_local_host(Some("localhost")));
        assert!(is_local_host(Some(&me)));
        assert!(is_local_host(Some(&me.to_uppercase())));
        assert!(is_local_host(Some(&format!("{me}.local"))));
        assert!(!is_local_host(Some("some-server-far-away")));
    }

    #[test]
    fn resolves_macos_app_bundle_path() {
        assert_eq!(
            macos_app_bundle_for_exe(Path::new(
                "/Applications/WezTerm.app/Contents/MacOS/wezterm-gui"
            )),
            Some(PathBuf::from("/Applications/WezTerm.app"))
        );
        assert_eq!(
            macos_app_bundle_for_exe(Path::new(
                "/Users/alice/wezterm/out/WezTerm.app/Contents/MacOS/wezterm-gui"
            )),
            Some(PathBuf::from("/Users/alice/wezterm/out/WezTerm.app"))
        );
        assert_eq!(
            macos_app_bundle_for_exe(Path::new("/usr/local/bin/wezterm-gui")),
            None
        );
    }

    #[test]
    fn permission_denied_rows_and_root_state() {
        let root = PathBuf::from("/Users/alice");
        let docs = root.join("Documents");

        let mut view = FilesView::new();
        view.set_root(Some(root.clone()));
        view.listings.insert(
            root.clone(),
            Listing {
                read_at: Instant::now(),
                entries: vec![Entry {
                    name: "Documents".to_string(),
                    path: docs.clone(),
                    is_dir: true,
                    hidden: false,
                }],
                error: None,
                permission_denied: false,
            },
        );
        view.listings.insert(
            docs.clone(),
            Listing {
                read_at: Instant::now(),
                entries: vec![],
                error: Some("Cannot read Documents: Operation not permitted".to_string()),
                permission_denied: true,
            },
        );
        view.expanded
            .entry(root.clone())
            .or_default()
            .insert(docs.clone());

        view.refresh_rows();
        assert!(!view.root_permission_denied);
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.rows[0].kind, RowKind::Entry);
        assert_eq!(view.rows[0].name, "Documents");
        assert!(view.rows[0].expanded);
        assert_eq!(view.rows[1].kind, RowKind::PermissionNotice);
        assert_eq!(view.rows[1].depth, 1);
        assert_eq!(view.rows[1].path, docs);

        // Now verify denied root sets root_permission_denied cleanly.
        let mut denied_view = FilesView::new();
        denied_view.set_root(Some(docs.clone()));
        denied_view.listings.insert(
            docs.clone(),
            Listing {
                read_at: Instant::now(),
                entries: vec![],
                error: Some("Cannot read Documents: Operation not permitted".to_string()),
                permission_denied: true,
            },
        );
        denied_view.refresh_rows();
        assert!(denied_view.root_permission_denied);
        assert!(denied_view.rows.is_empty());
        if cfg!(target_os = "macos") {
            assert!(denied_view.message.is_none());
        } else {
            assert!(denied_view.message.is_some());
        }
    }
}
