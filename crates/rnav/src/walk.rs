//! Port of internal/codeindex/walk/walk.go: `RepoFiles` (via `walkPaths`),
//! `IgnoreFilter` (Ignored/Admits/SkipsDir), `IsAlwaysIgnoredPath`, `IsBinary`.
//!
//! Same rules, same order of checks and syscalls per entry as Go. Same
//! parallelism shape: root files first, then top-level directories fanned out
//! over NumCPU walkers, every admitted path handed to ONE consumer (Go's
//! `paths` channel + single goroutine running fn). Paths are repo-relative.

use crate::gitignore::Matcher;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

pub const ALWAYS_IGNORE: &[&str] = &[".git", ".rnav", ".claude"];
pub const DEFAULT_IGNORE: &[&str] = &[
    ".git",
    ".claude",
    "node_modules",
    "vendor",
    "__pycache__",
    ".venv",
    "venv",
    "target",
    "build",
    "dist",
    ".next",
    ".idea",
    ".vscode",
    "bin",
    "obj",
    ".luarocks",
    "zig-cache",
    "zig-out",
    ".zig-cache",
    ".bundle",
];
pub const MAX_SIZE: u64 = 1 << 20;

/// A directory entry's name as Go sees it, `bstr`-encoded (bstr.rs).
pub fn name_of(n: &std::ffi::OsStr) -> String {
    crate::bstr::from_os(n)
}

pub fn is_always_ignored_path(rel: &str) -> bool {
    rel.split('/').any(|seg| ALWAYS_IGNORE.contains(&seg))
}

pub fn is_binary(data: &[u8]) -> bool {
    data[..data.len().min(8000)].contains(&0)
}

pub fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        let mut s = String::with_capacity(dir.len() + 1 + name.len());
        s.push_str(dir);
        s.push('/');
        s.push_str(name);
        s
    }
}

pub struct Walker<'a> {
    root: &'a Path,
    gi: Option<Matcher>,
}

impl<'a> Walker<'a> {
    pub fn new(root: &'a Path) -> Self {
        Walker { root, gi: Matcher::load(root, false) }
    }

    fn should_ignore_dir(&self, name: &str, rel: &str) -> bool {
        if ALWAYS_IGNORE.contains(&name) {
            return true;
        }
        if std::fs::metadata(crate::bstr::join(self.root, rel).join(".git")).is_ok() {
            return true;
        }
        match &self.gi {
            Some(gi) => gi.is_ignored(rel, true),
            None => DEFAULT_IGNORE.contains(&name),
        }
    }

    fn admit_file(&self, rel: &str, name: &str, ft: std::fs::FileType) -> bool {
        if ALWAYS_IGNORE.contains(&name) || is_go_symlink(ft, &crate::bstr::join(self.root, rel)) {
            return false;
        }
        if let Some(gi) = &self.gi {
            if gi.is_ignored(rel, false) {
                return false;
            }
        }
        match std::fs::symlink_metadata(crate::bstr::join(self.root, rel)) {
            Ok(md) => md.len() <= MAX_SIZE,
            Err(_) => false,
        }
    }

    /// filepath.WalkDir over one subtree (lexical order).
    fn walk_dir(&self, rel: &str, out: &mut dyn FnMut(String)) {
        let rd = match std::fs::read_dir(crate::bstr::join(self.root, rel)) {
            Ok(rd) => rd,
            Err(_) => return,
        };
        let mut ents: Vec<(String, std::fs::FileType)> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let ft = e.file_type().ok()?;
                Some((name_of(&e.file_name()), ft))
            })
            .collect();
        ents.sort_unstable_by(|a, b| crate::bstr::cmp(&a.0, &b.0));
        for (name, ft) in ents {
            let child = join(rel, &name);
            if ft.is_dir() {
                if !self.should_ignore_dir(&name, &child) {
                    self.walk_dir(&child, out);
                }
            } else if self.admit_file(&child, &name, ft) {
                out(child);
            }
        }
    }

    /// RepoFiles: every admitted file (repo-relative) is passed to `consume`
    /// on the calling thread, while walker threads produce them.
    pub fn each(&self, mut consume: impl FnMut(String)) {
        let rd = match std::fs::read_dir(self.root) {
            Ok(rd) => rd,
            Err(_) => return,
        };
        let mut ents: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        ents.sort_by_key(|e| e.file_name());
        let mut dirs = Vec::new();
        for e in &ents {
            let name = name_of(&e.file_name());
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                continue;
            }
            if self.admit_file(&name, &name, ft) {
                consume(name);
            }
        }
        for e in &ents {
            let name = name_of(&e.file_name());
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() && !self.should_ignore_dir(&name, &name) {
                dirs.push(name);
            }
        }
        let next = AtomicUsize::new(0);
        let (tx, rx) = mpsc::sync_channel::<Vec<String>>(64);
        std::thread::scope(|s| {
            for _ in 0..num_cpu() {
                let tx = tx.clone();
                let next = &next;
                let dirs = &dirs;
                s.spawn(move || loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= dirs.len() {
                        break;
                    }
                    // Batch per 64 paths: same pipeline shape as Go's
                    // buffered channel, fewer wakeups.
                    let mut batch = Vec::with_capacity(64);
                    self.walk_dir(&dirs[i], &mut |p| {
                        batch.push(p);
                        if batch.len() == 64 {
                            let _ = tx.send(std::mem::take(&mut batch));
                        }
                    });
                    if !batch.is_empty() {
                        let _ = tx.send(batch);
                    }
                });
            }
            drop(tx);
            for batch in rx {
                for p in batch {
                    consume(p);
                }
            }
        });
    }

    pub fn collect(&self) -> Vec<String> {
        let mut v = Vec::new();
        self.each(|p| v.push(p));
        v
    }
}

/// Whether Go's DirEntry.Type() has ModeSymlink: any symlink on Unix; on
/// Windows only IO_REPARSE_TAG_SYMLINK. A junction is ModeIrregular there
/// (Go 1.23+), neither dir nor link, so Go's walk admits it as a file, and
/// so does this one (Rust's FileType calls every name-surrogate a symlink).
fn is_go_symlink(ft: std::fs::FileType, abs: &Path) -> bool {
    #[cfg(windows)]
    if ft.is_symlink() {
        return crate::gopath::win::go_symlink(abs);
    }
    let _ = abs;
    ft.is_symlink()
}

/// Whether Go's os.Lstat says Mode().IsRegular(): on Windows a reparse point
/// other than DEDUP is irregular even when it is a file.
fn is_go_regular(abs: &Path, md: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        return crate::gopath::win::go_regular(abs, md);
    }
    #[allow(unreachable_code)]
    {
        let _ = abs;
        md.file_type().is_file()
    }
}

pub fn num_cpu() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

/// walk.IgnoreFilter: the walker's rules for a single path.
pub struct IgnoreFilter {
    gi: Option<Matcher>,
}

impl IgnoreFilter {
    pub fn new(root: &Path) -> Self {
        IgnoreFilter { gi: Matcher::load(root, false) }
    }

    pub fn ignored(&self, rel: &str) -> bool {
        if is_always_ignored_path(rel) {
            return true;
        }
        let segs: Vec<&str> = rel.split('/').collect();
        match &self.gi {
            None => segs.iter().any(|s| DEFAULT_IGNORE.contains(s)),
            Some(gi) => {
                let mut end = 0;
                for (i, s) in segs.iter().enumerate() {
                    if i + 1 == segs.len() {
                        break;
                    }
                    end += s.len() + if i > 0 { 1 } else { 0 };
                    if gi.is_ignored(&rel[..end], true) {
                        return true;
                    }
                }
                gi.is_ignored(rel, false)
            }
        }
    }

    pub fn admits(&self, root: &Path, rel: &str) -> bool {
        if self.ignored(rel) {
            return false;
        }
        let abs = crate::bstr::join(root, rel);
        match std::fs::symlink_metadata(&abs) {
            Ok(md) if is_go_regular(&abs, &md) && md.len() <= MAX_SIZE => {}
            _ => return false,
        }
        let mut dir = parent(rel);
        while dir != "." && dir != "/" {
            if std::fs::metadata(crate::bstr::join(root, dir).join(".git")).is_ok() {
                return false;
            }
            dir = parent(dir);
        }
        true
    }

    pub fn skips_dir(&self, root: &Path, rel: &str) -> bool {
        if rel == "." || rel.is_empty() {
            return false;
        }
        if is_always_ignored_path(rel) {
            return true;
        }
        let segs: Vec<&str> = rel.split('/').collect();
        match &self.gi {
            None => {
                if segs.iter().any(|s| DEFAULT_IGNORE.contains(s)) {
                    return true;
                }
            }
            Some(gi) => {
                let mut end = 0;
                for (i, s) in segs.iter().enumerate() {
                    end += s.len() + if i > 0 { 1 } else { 0 };
                    if gi.is_ignored(&rel[..end], true) {
                        return true;
                    }
                }
            }
        }
        std::fs::metadata(crate::bstr::join(root, rel).join(".git")).is_ok()
    }
}

/// path.Dir for clean slash-relative paths.
pub fn parent(p: &str) -> &str {
    match p.rfind('/') {
        Some(0) => "/",
        Some(i) => &p[..i],
        None => ".",
    }
}
