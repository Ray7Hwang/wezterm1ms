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
    let out = match git(top)
        .args(["status", "--porcelain=v1", "-z", "--untracked-files=all"])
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

fn nested_repos(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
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
        if SKIP.contains(&name.as_ref()) {
            continue;
        }
        let path = entry.path();
        if path.join(".git").exists() {
            out.push(path.clone());
        }
        nested_repos(&path, depth + 1, out);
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
    nested_repos(root, 1, &mut repos);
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
}
