//! Git status for the files view, as in the explorer of an editor: the
//! changed files and the folders with changes in them. `git status` runs
//! on another thread, for the repository the root is in and for the
//! repositories nested a few levels below the root, as a project folder
//! often has its source in a repository of its own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// How deep below the root nested repositories are looked for
const NESTED_DEPTH: usize = 3;
/// Directories not looked into for nested repositories
const SKIP: &[&str] = &[".git", "target", "node_modules", ".venv", "venv"];
/// macOS bundle extensions that are opaque packages rather than project folders
#[cfg(target_os = "macos")]
const BUNDLE_EXTS: &[&str] = &[
    "app",
    "bundle",
    "dmg",
    "framework",
    "kext",
    "musiclibrary",
    "photoslibrary",
    "pkg",
    "playground",
    "plugin",
    "tvlibrary",
    "xcodeproj",
    "xcworkspace",
];
/// Folders under $HOME protected by macOS TCC (accessing their contents pops up
/// system permission prompts).
#[cfg(target_os = "macos")]
const MACOS_HOME_TCC_DIRS: &[&str] = &[
    "Applications",
    "Desktop",
    "Documents",
    "Downloads",
    "Library",
    "Movies",
    "Music",
    "Pictures",
    "Public",
    ".Trash",
];
/// Top-level macOS roots whose children can trigger Removable/Network Volumes
/// or system privacy prompts.
#[cfg(target_os = "macos")]
const MACOS_ROOT_TCC_DIRS: &[&str] = &["/Volumes", "/Network", "/System", "/Library"];

/// Lexically resolves `.` and `..` without touching the filesystem (so it
/// never triggers macOS TCC prompts).
fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Broad or system-level roots where recursively scanning for nested git repos
/// is both slow and triggers macOS TCC permission prompts for every protected
/// folder under $HOME or /Volumes.
fn is_broad_root_with_home(path: &Path, home: Option<&Path>) -> bool {
    let norm = normalize_lexical(path);
    let path = norm.as_path();
    if path.parent().is_none() {
        return true;
    }
    if let Some(home) = home {
        if path == home {
            return true;
        }
        #[cfg(target_os = "macos")]
        {
            // ~/Library contains many separate TCC sub-zones (Calendars,
            // Contacts, Mail, Messages, Safari, Mobile Documents, Containers...)
            let lib = home.join("Library");
            if path == lib || path.starts_with(&lib) {
                return true;
            }
        }
    }
    #[cfg(unix)]
    {
        if matches!(
            path.to_str(),
            Some(
                "/Users"
                    | "/home"
                    | "/Volumes"
                    | "/Network"
                    | "/System"
                    | "/Library"
                    | "/Applications"
                    | "/private"
                    | "/var"
                    | "/etc"
                    | "/opt"
                    | "/usr"
                    | "/tmp"
                    | "/private/tmp"
            )
        ) {
            return true;
        }
    }
    false
}

fn is_broad_root(path: &Path) -> bool {
    is_broad_root_with_home(path, Some(config::HOME_DIR.as_path()))
}

/// If `path` sits inside a macOS TCC-protected zone (e.g. ~/Desktop,
/// ~/Documents, ~/Downloads, ~/Library, /Volumes), returns that zone's root.
#[cfg(target_os = "macos")]
fn macos_tcc_zone_with_home(path: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let norm = normalize_lexical(path);
    let path = norm.as_path();
    if let Some(home) = home {
        if let Ok(rel) = path.strip_prefix(home) {
            if let Some(std::path::Component::Normal(first)) = rel.components().next() {
                if let Some(name) = first.to_str() {
                    if MACOS_HOME_TCC_DIRS.contains(&name) {
                        return Some(home.join(name));
                    }
                }
            }
        }
    }
    for root in MACOS_ROOT_TCC_DIRS {
        let zone = Path::new(root);
        if path == zone || path.starts_with(zone) {
            return Some(zone.to_path_buf());
        }
    }
    None
}

/// Whether probing `target` from `base` would cross into a macOS TCC-protected
/// folder that `base` is not already inside.
pub(super) fn crosses_into_tcc_zone(base: &Path, target: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        crosses_into_tcc_zone_with_home(base, target, Some(config::HOME_DIR.as_path()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (base, target);
        false
    }
}

#[cfg(target_os = "macos")]
fn crosses_into_tcc_zone_with_home(base: &Path, target: &Path, home: Option<&Path>) -> bool {
    let base_norm = normalize_lexical(base);
    match macos_tcc_zone_with_home(target, home) {
        Some(zone) => !base_norm.starts_with(&zone),
        None => false,
    }
}

#[cfg(target_os = "macos")]
fn is_macos_bundle_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|ext| BUNDLE_EXTS.iter().any(|b| b.eq_ignore_ascii_case(ext)))
        .unwrap_or(false)
}

/// In the order of importance, for the folders: a folder shows the most
/// important status of what is in it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GitStatus {
    Untracked,
    Added,
    Renamed,
    Modified,
    Deleted,
    Conflict,
}

impl GitStatus {
    pub fn letter(self) -> &'static str {
        match self {
            Self::Untracked => "U",
            Self::Added => "A",
            Self::Renamed => "R",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Conflict => "C",
        }
    }

    /// The ANSI color of the status
    pub fn color_index(self) -> usize {
        match self {
            Self::Untracked | Self::Added => 2,
            Self::Renamed => 4,
            Self::Modified => 3,
            Self::Deleted | Self::Conflict => 1,
        }
    }

    fn from_xy(xy: &[u8]) -> Self {
        let (x, y) = (xy[0], xy[1]);
        if xy == b"??" {
            Self::Untracked
        } else if x == b'U' || y == b'U' || xy == b"AA" || xy == b"DD" {
            Self::Conflict
        } else if x == b'D' || y == b'D' {
            Self::Deleted
        } else if x == b'A' {
            Self::Added
        } else if x == b'R' || x == b'C' {
            Self::Renamed
        } else {
            Self::Modified
        }
    }
}

/// A path as a key: on Windows paths are not case sensitive, and git
/// writes them with forward slashes
pub fn key(path: &Path) -> String {
    let s = path.to_string_lossy();
    if cfg!(windows) {
        s.replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    } else {
        s.trim_end_matches('/').to_string()
    }
}

#[derive(Default)]
pub struct GitMap {
    /// Changed files
    pub files: HashMap<String, GitStatus>,
    /// Folders with changes in them, up to the root
    pub dirs: HashMap<String, GitStatus>,
    /// The branch the root is on, when it is in a repository
    pub branch: Option<String>,
}

impl GitMap {
    pub fn file(&self, path: &Path) -> Option<GitStatus> {
        self.files.get(&key(path)).copied()
    }

    pub fn dir(&self, path: &Path) -> Option<GitStatus> {
        self.dirs.get(&key(path)).copied()
    }

    fn add(&mut self, root: &Path, path: PathBuf, status: GitStatus) {
        let root_key = key(root);
        let mut dir = path.parent();
        self.files.insert(key(&path), status);
        // The folders between the file and the root
        while let Some(d) = dir {
            let k = key(d);
            if k.len() <= root_key.len() || !k.starts_with(&root_key) {
                break;
            }
            let entry = self.dirs.entry(k).or_insert(status);
            if status > *entry {
                *entry = status;
            }
            dir = d.parent();
        }
    }
}

fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    // Reading the status must not take index.lock: a `git commit` of the
    // user's at the same time would fail on it
    cmd.arg("--no-optional-locks").arg("-C").arg(dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// The top of the repository `dir` is in
fn toplevel(dir: &Path) -> Option<PathBuf> {
    let out = git(dir)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

/// The name of the branch, also before its first commit; None on a
/// detached HEAD
fn branch(dir: &Path) -> Option<String> {
    let out = git(dir)
        .args(["symbolic-ref", "--short", "-q", "HEAD"])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !s.is_empty()).then_some(s)
}

/// Adds the status of the repository whose top is `top`
fn status(top: &Path, root: &Path, map: &mut GitMap) {
    // If someone has a dotfiles repo rooted directly at $HOME or /, avoid
    // walking untracked folders like ~/Desktop, ~/Documents, ~/Library.
    let untracked = if is_broad_root(top) {
        "--untracked-files=no"
    } else {
        "--untracked-files=all"
    };
    let out = match git(top)
        .args(["status", "--porcelain=v1", "-z", untracked])
        .output()
    {
        Ok(out) if out.status.success() => out.stdout,
        _ => return,
    };
    let mut parts = out.split(|b| *b == 0);
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let xy = &entry[..2];
        // A rename or copy is followed by the path it came from
        if xy[0] == b'R' || xy[0] == b'C' {
            parts.next();
        }
        let rel = String::from_utf8_lossy(&entry[3..]);
        let mut path = top.to_path_buf();
        for part in rel.split('/').filter(|p| !p.is_empty()) {
            path.push(part);
        }
        map.add(root, path, GitStatus::from_xy(xy));
    }
}

fn nested_repos(root: &Path, dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > NESTED_DEPTH {
        return;
    }
    let iter = match std::fs::read_dir(dir) {
        Ok(iter) => iter,
        Err(_) => return,
    };
    for entry in iter.flatten() {
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || SKIP.contains(&name.as_ref()) {
            continue;
        }
        #[cfg(target_os = "macos")]
        if is_macos_bundle_name(&name) {
            continue;
        }
        let path = entry.path();
        if crosses_into_tcc_zone(root, &path) {
            continue;
        }
        if path.join(".git").exists() {
            out.push(path.clone());
        }
        nested_repos(root, &path, depth + 1, out);
    }
}

/// The status of everything under `root`; runs git, so not on the GUI
/// thread
pub fn read(root: &Path) -> GitMap {
    let mut map = GitMap::default();
    let mut repos = vec![];
    if let Some(top) = toplevel(root) {
        map.branch = branch(root);
        repos.push(as_under(&top, root));
    }
    if !is_broad_root(root) {
        nested_repos(root, root, 1, &mut repos);
    }
    for top in repos {
        status(&top, root, &mut map);
    }
    map
}

/// git names the top of a repository by its real path: on macOS /tmp/x is
/// /private/tmp/x, and a folder reached through a symbolic link is where
/// the link points. The tree is under root as the shell names it, so the
/// top is named that way too.
fn as_under(top: &Path, root: &Path) -> PathBuf {
    if cfg!(windows) || top.starts_with(root) || root.starts_with(top) {
        return top.to_path_buf();
    }
    let real = match std::fs::canonicalize(root) {
        Ok(real) => real,
        Err(_) => return top.to_path_buf(),
    };
    // root is real/..., or the top is in root
    if let Ok(rest) = real.strip_prefix(top) {
        let up = rest.components().count();
        if let Some(t) = root.ancestors().nth(up) {
            return t.to_path_buf();
        }
    } else if let Ok(rest) = top.strip_prefix(&real) {
        return root.join(rest);
    }
    top.to_path_buf()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn folders_show_the_most_important_status() {
        let root = Path::new("/p");
        let mut map = GitMap::default();
        map.add(root, PathBuf::from("/p/a/b/new.txt"), GitStatus::Untracked);
        map.add(root, PathBuf::from("/p/a/old.txt"), GitStatus::Modified);
        assert_eq!(map.dir(Path::new("/p/a")), Some(GitStatus::Modified));
        assert_eq!(map.dir(Path::new("/p/a/b")), Some(GitStatus::Untracked));
        assert_eq!(map.dir(Path::new("/p")), None);
        assert_eq!(map.file(Path::new("/p/a/old.txt")), Some(GitStatus::Modified));
    }

    #[test]
    fn skips_broad_roots_and_macos_tcc_zones() {
        let home = Path::new("/Users/alice");
        assert!(is_broad_root_with_home(home, Some(home)));
        assert!(is_broad_root_with_home(Path::new("/"), Some(home)));
        assert!(!is_broad_root_with_home(
            Path::new("/Users/alice/Documents/code"),
            Some(home)
        ));
        #[cfg(target_os = "macos")]
        {
            assert!(is_broad_root_with_home(
                Path::new("/Users/alice/Library"),
                Some(home)
            ));
            assert!(is_broad_root_with_home(
                Path::new("/Users/alice/Library/Application Support"),
                Some(home)
            ));
            assert!(crosses_into_tcc_zone_with_home(
                home,
                Path::new("/Users/alice/Desktop"),
                Some(home)
            ));
            assert!(crosses_into_tcc_zone_with_home(
                home,
                Path::new("/Users/alice/Documents"),
                Some(home)
            ));
            assert!(crosses_into_tcc_zone_with_home(
                home,
                Path::new("/Users/alice/Downloads"),
                Some(home)
            ));
            assert!(crosses_into_tcc_zone_with_home(
                home,
                Path::new("/Users/alice/Library/Mobile Documents/iCloud"),
                Some(home)
            ));
            assert!(crosses_into_tcc_zone_with_home(
                home,
                Path::new("/Volumes/Backup"),
                Some(home)
            ));
            // Already inside ~/Documents: scanning project subfolders is allowed
            assert!(!crosses_into_tcc_zone_with_home(
                Path::new("/Users/alice/Documents/code"),
                Path::new("/Users/alice/Documents/code/wezterm1ms"),
                Some(home)
            ));
            assert!(crosses_into_tcc_zone_with_home(
                home,
                Path::new("/Users/alice/work/../Documents/secret"),
                Some(home)
            ));
            assert!(is_broad_root_with_home(
                Path::new("/Users/alice/."),
                Some(home)
            ));
            assert!(is_macos_bundle_name("Photos Library.photoslibrary"));
            assert!(is_macos_bundle_name("WezTerm.app"));
            assert!(!is_macos_bundle_name("wezterm1ms"));
        }
    }
}
