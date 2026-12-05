//! Port of internal/codeindex/walk/walk.go `walkPaths`/`RepoFiles`: the repo
//! file enumeration every `files`/`refs`/`plan` call runs before reading.
//!
//! Same rules, same order of checks, same syscalls per entry (readdir d_type,
//! lstat for the 1 MiB size cap, stat of `<dir>/.git` per directory). Same
//! parallelism shape: top-level directories fanned out over NumCPU workers.
//! Paths are handed out repo-relative (Go recomputes them with filepath.Rel).

use crate::gitignore::Matcher;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const ALWAYS_IGNORE: &[&str] = &[".git", ".rnav", ".claude"];
const DEFAULT_IGNORE: &[&str] = &[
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
const MAX_SIZE: u64 = 1 << 20;

pub struct Walker<'a> {
    root: &'a Path,
    gi: Option<Matcher>,
}

fn join(dir: &str, name: &str) -> String {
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

impl<'a> Walker<'a> {
    pub fn new(root: &'a Path, compiled: bool) -> Self {
        Walker { root, gi: Matcher::load(root, compiled) }
    }

    fn should_ignore_dir(&self, name: &str, rel: &str) -> bool {
        if ALWAYS_IGNORE.contains(&name) {
            return true;
        }
        // Nested repos / worktrees are their own root (rel is never the root here).
        if std::fs::metadata(self.root.join(rel).join(".git")).is_ok() {
            return true;
        }
        match &self.gi {
            Some(gi) => gi.is_ignored(rel, true),
            None => DEFAULT_IGNORE.contains(&name),
        }
    }

    /// Visit a file entry; returns its repo-relative path if admitted.
    fn admit_file(&self, rel: &str, name: &str, ft: std::fs::FileType) -> bool {
        if ALWAYS_IGNORE.contains(&name) || ft.is_symlink() {
            return false;
        }
        if let Some(gi) = &self.gi {
            if gi.is_ignored(rel, false) {
                return false;
            }
        }
        match std::fs::symlink_metadata(self.root.join(rel)) {
            Ok(md) => md.len() <= MAX_SIZE,
            Err(_) => false,
        }
    }

    /// filepath.WalkDir over one subtree (lexical order), collecting admitted files.
    fn walk_dir(&self, rel: &str, out: &mut Vec<String>) {
        let rd = match std::fs::read_dir(self.root.join(rel)) {
            Ok(rd) => rd,
            Err(_) => return,
        };
        let mut ents: Vec<(String, std::fs::FileType)> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let ft = e.file_type().ok()?;
                Some((e.file_name().to_string_lossy().into_owned(), ft))
            })
            .collect();
        ents.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        for (name, ft) in ents {
            let child = join(rel, &name);
            if ft.is_dir() {
                if !self.should_ignore_dir(&name, &child) {
                    self.walk_dir(&child, out);
                }
            } else if self.admit_file(&child, &name, ft) {
                out.push(child);
            }
        }
    }

    /// All admitted files, repo-relative, in no particular order.
    pub fn repo_files(&self, threads: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut dirs = Vec::new();
        let rd = match std::fs::read_dir(self.root) {
            Ok(rd) => rd,
            Err(_) => return out,
        };
        let mut ents: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        ents.sort_by_key(|e| e.file_name());
        for e in ents {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if !self.should_ignore_dir(&name, &name) {
                    dirs.push(name);
                }
            } else if self.admit_file(&name, &name, ft) {
                out.push(name);
            }
        }
        let next = AtomicUsize::new(0);
        let merged = Mutex::new(out);
        std::thread::scope(|s| {
            for _ in 0..threads.max(1) {
                s.spawn(|| {
                    let mut local = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= dirs.len() {
                            break;
                        }
                        self.walk_dir(&dirs[i], &mut local);
                    }
                    merged.lock().unwrap().extend(local);
                });
            }
        });
        merged.into_inner().unwrap()
    }
}

pub fn num_cpu() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}
