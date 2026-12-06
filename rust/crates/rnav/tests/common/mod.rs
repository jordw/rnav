//! Shared harness for the CLI tests ported from Go (rust/GO-TESTS-cmd.md):
//! a scratch repository with its own HOME, USERPROFILE and RNAV_HOME, and
//! `rnav` run on it natively. A command that would be handed to the Go
//! binary fails loudly instead: RNAV_GO points at a file that does not
//! exist and nothing named rnav-go sits next to the test binary.
#![allow(dead_code)] // each test file uses part of it

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Every command this build runs natively (handoff::implemented, less the
/// hidden ones). Ported tests switch them all on.
pub const NATIVE: &str = "files,orient,focus,plan,commit,verify,changed,refs,help,version,install";

pub fn rnav_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rnav"))
}

/// One rnav run.
#[derive(Debug)]
pub struct Run {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    /// stdout then stderr (Go's CombinedOutput, near enough for `contains`).
    pub fn out(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
    #[track_caller]
    pub fn ok(&self) -> &Self {
        assert_eq!(self.code, 0, "exit {}\nstdout:\n{}\nstderr:\n{}", self.code, self.stdout, self.stderr);
        self
    }
}

/// A scratch dir: `root` (the repository), `home` (HOME/USERPROFILE),
/// `rnav_home` (RNAV_HOME). Removed on drop.
pub struct Repo {
    pub base: PathBuf,
    pub root: PathBuf,
    pub home: PathBuf,
    pub rnav_home: PathBuf,
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn scratch(tag: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("rnav-it-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::canonicalize(&d).unwrap()
}

impl Repo {
    /// A repository marked by an empty .git directory (dispatch's codeRepo):
    /// enough for rnav to find its root, no git needed.
    pub fn plain(tag: &str, files: &[(&str, &str)]) -> Repo {
        let r = Repo::bare(tag);
        std::fs::create_dir_all(r.root.join(".git")).unwrap();
        for (p, b) in files {
            r.write(p, b);
        }
        r
    }

    /// A directory with no .git at all (the repo root is the cwd).
    pub fn bare(tag: &str) -> Repo {
        let base = scratch(tag);
        let r = Repo { root: base.join("repo"), home: base.join("home"), rnav_home: base.join("rnav-home"), base };
        for d in [&r.root, &r.home, &r.rnav_home] {
            std::fs::create_dir_all(d).unwrap();
        }
        r
    }

    /// A real git repository with `files` committed (e2e_test.go newE2ERepo).
    pub fn git_repo(tag: &str, files: &[(&str, &str)]) -> Repo {
        let r = Repo::bare(tag);
        for (p, b) in files {
            r.write(p, b);
        }
        r.git(&["init", "-q"]);
        r.git(&["add", "-A"]);
        r.git(&["commit", "-q", "-m", "init"]);
        r
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.root.clone(), |p, c| p.join(c))
    }

    pub fn write(&self, rel: &str, body: &str) {
        self.write_bytes(rel, body.as_bytes());
    }

    pub fn write_bytes(&self, rel: &str, body: &[u8]) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    pub fn read(&self, rel: &str) -> String {
        String::from_utf8(std::fs::read(self.path(rel)).unwrap()).unwrap()
    }

    /// git in the repository, with no user or system config; trimmed stdout.
    #[track_caller]
    pub fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t.invalid", "-c", "core.autocrlf=false"])
            .args(args)
            .current_dir(&self.root)
            .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
            .output()
            .expect("git");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// The index directories under RNAV_HOME (one per repository).
    pub fn rnav_dirs(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(self.rnav_home.join("repos"))
            .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        v.sort();
        v
    }

    /// rnav in the repository root, stdin empty.
    pub fn rnav(&self, args: &[&str]) -> Run {
        self.run(&self.root, args, None, &[])
    }

    /// rnav with stdin from a regular file holding `stdin` (how a shell hands
    /// over a heredoc).
    pub fn rnav_stdin(&self, stdin: &str, args: &[&str]) -> Run {
        self.run(&self.root, args, Some(stdin.as_bytes()), &[])
    }

    /// rnav in `cwd`, with extra environment.
    pub fn run(&self, cwd: &Path, args: &[&str], stdin: Option<&[u8]>, env: &[(&str, &str)]) -> Run {
        let mut c = Command::new(rnav_bin());
        c.args(args).current_dir(cwd);
        for k in ["RNAV_VERIFY_CMD", "RNAV_FROM_RS", "RNAV_RS_GO_WRITER", "RNAV_RS_WALKCHECK", "RNAV_CHANGED_FILES"] {
            c.env_remove(k);
        }
        c.env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("RNAV_HOME", &self.rnav_home)
            .env("RNAV_RS_NATIVE", std::env::var("RNAV_IT_NATIVE").unwrap_or_else(|_| NATIVE.to_string()))
            .env("RNAV_GO", go_binary(&self.base))
            .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
            .env("GIT_CONFIG_NOSYSTEM", "1");
        for (k, v) in env {
            c.env(k, v);
        }
        match stdin {
            None => {
                c.stdin(Stdio::null());
            }
            Some(data) => {
                let p = self.base.join(format!("stdin-{}", STDIN_N.fetch_add(1, Ordering::Relaxed)));
                std::fs::write(&p, data).unwrap();
                c.stdin(std::fs::File::open(&p).unwrap());
            }
        }
        let out = c.output().expect("run rnav");
        Run {
            code: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }
}

static STDIN_N: AtomicUsize = AtomicUsize::new(0);

/// RNAV_IT_NATIVE (unset in CI) overrides the native list: with it empty
/// and RNAV_IT_GO set, every test runs against Go (how the ports were
/// checked to say what Go said).
///
/// Where a hand-off goes: a file that does not exist, so it fails loudly.
/// RNAV_IT_GO (unset in CI) names a Go rnav instead, to check the tests that
/// wait for a native port (`cargo test -- --ignored`) against Go before it
/// lands.
fn go_binary(base: &Path) -> PathBuf {
    match std::env::var_os("RNAV_IT_GO") {
        Some(g) if !g.is_empty() => PathBuf::from(g),
        _ => base.join("no-such-rnav-go"),
    }
}

/// e2e_test.go goFiles: a small Go package, n files, each with a function
/// and a type.
pub fn go_files(n: usize) -> Vec<(String, String)> {
    let mut v = vec![("go.mod".to_string(), "module example.com/m\n\ngo 1.24\n".to_string())];
    for i in 0..n {
        v.push((
            format!("pkg/f{i:03}.go"),
            format!("package pkg\n\n// Func{i:03} is number {i}.\nfunc Func{i:03}() int {{ return {i} }}\n\ntype Type{i:03} struct{{ N int }}\n"),
        ));
    }
    v
}

pub fn refs(v: &[(String, String)]) -> Vec<(&str, &str)> {
    v.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
}
