//! The walk cache's snapshot (Unix): see walkcache.rs for the argument.
use super::{check_against_walk, mark, par_map, trace, Admitted};
use crate::gitignore::Matcher;
use crate::walk::{self, ALWAYS_IGNORE, DEFAULT_IGNORE, MAX_SIZE};
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const SNAP_FILE: &str = "rs-walk.snap";
const MAGIC: &[u8; 16] = b"rnav-rs-walk 03\n";
/// A directory or `.gitignore` changed less than this long before it was
/// observed is re-checked by content (re-listed, or a full walk): covers
/// coarse file-system timestamps (1-2 s on some) and the kernel's coarse
/// clock. The index's tick uses 2 s for the same purpose (DIR_MTIME_SLACK).
const SLACK: i64 = 3_000_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Stat {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: i64,
    ctime: i64,
}

impl Stat {
    fn of(md: &fs::Metadata) -> Stat {
        Stat {
            dev: md.dev(),
            ino: md.ino(),
            size: md.size(),
            mtime: md.mtime() * 1_000_000_000 + md.mtime_nsec(),
            ctime: md.ctime() * 1_000_000_000 + md.ctime_nsec(),
        }
    }
    fn safe(&self, t0: i64) -> bool {
        self.mtime < t0 - SLACK && self.ctime < t0 - SLACK
    }
}

#[derive(Clone, Debug)]
struct Rec {
    /// Repo-relative directory, "" for the root.
    path: String,
    nested: bool,
    /// Observed outside the racy window: an equal stat proves an equal listing.
    safe: bool,
    st: Stat,
    /// The directory's `.gitignore` (entered dirs only): its stat and
    /// whether that was observed safely.
    gi: Option<(Stat, bool)>,
    /// Eligible file names, each followed by a NUL (a name has none): one
    /// allocation per directory, not per file.
    files: String,
}

impl Rec {
    fn names(&self) -> impl Iterator<Item = &str> {
        self.files.split_terminator('\0')
    }
}

/// Something the snapshot cannot vouch for: walk, and keep no snapshot.
struct Unsafe;

fn now_ns() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(0)
}

fn join(dir: &str, name: &str) -> String {
    walk::join(dir, name)
}

/// One walk (full, or of new subtrees) with the walker's rules.
struct Walk<'a> {
    root: &'a Path,
    gi: Option<Matcher>,
    t0: i64,
    /// File systems (st_dev) already checked by `trusted_fs`.
    devs: std::cell::RefCell<Vec<(u64, bool)>>,
}

impl<'a> Walk<'a> {
    fn new(root: &'a Path, t0: i64) -> Walk<'a> {
        Walk { root, gi: Matcher::load(root, false), t0, devs: Default::default() }
    }

    /// A directory about to be recorded must sit on a file system whose
    /// directory times keep the promise the cache relies on (`trusted_fs`),
    /// checked once per st_dev; else no snapshot at all.
    fn trust(&self, rel: &str, st: &Stat) -> Result<(), Unsafe> {
        let mut devs = self.devs.borrow_mut();
        let ok = match devs.iter().find(|d| d.0 == st.dev) {
            Some(&(_, ok)) => ok,
            None => {
                let ok = trusted_fs(&crate::bstr::join(self.root, rel));
                devs.push((st.dev, ok));
                ok
            }
        };
        if ok {
            Ok(())
        } else {
            Err(Unsafe)
        }
    }

    fn lstat(&self, rel: &str) -> Option<Stat> {
        fs::symlink_metadata(crate::bstr::join(self.root, rel)).ok().map(|m| Stat::of(&m))
    }

    fn dir_ignored(&self, name: &str, rel: &str) -> bool {
        match &self.gi {
            Some(gi) => gi.is_ignored(rel, true),
            None => DEFAULT_IGNORE.contains(&name),
        }
    }

    /// A non-ignored directory `rel` met in a listing (or re-checked): its
    /// record, nested or walked. Its stat is taken first, so a later `.git`
    /// change or entry change moves what was recorded.
    fn child_dir(&self, rel: &str, out: &mut Vec<Rec>) -> Result<(), Unsafe> {
        let Some(st) = self.lstat(rel) else {
            // Gone between the listing and here: the walk would find nothing.
            return Ok(());
        };
        if self.nested(rel)? {
            self.trust(rel, &st)?;
            out.push(Rec {
                path: rel.to_string(),
                nested: true,
                safe: st.safe(self.t0),
                st,
                gi: None,
                files: String::new(),
            });
            return Ok(());
        }
        self.subtree(rel, st, out)
    }

    /// The walker's `.git` test (os.Stat, following symlinks); a `.git`
    /// that is a symlink can change without its directory changing.
    fn nested(&self, rel: &str) -> Result<bool, Unsafe> {
        let git = crate::bstr::join(self.root, rel).join(".git");
        if fs::metadata(&git).is_err() {
            return Ok(false);
        }
        match fs::symlink_metadata(&git) {
            Ok(m) if m.file_type().is_symlink() => Err(Unsafe),
            _ => Ok(true),
        }
    }

    /// The walk of an entered directory whose stat `st` was taken before
    /// this readdir; records it and every directory below it.
    fn subtree(&self, rel: &str, st: Stat, out: &mut Vec<Rec>) -> Result<(), Unsafe> {
        let (rec, dirs) = self.list(rel, st)?;
        out.push(rec);
        for d in dirs {
            self.child_dir(&d, out)?;
        }
        Ok(())
    }

    /// One directory's listing: its record, and the child directories the
    /// walk would descend into or test for `.git` (not ignored).
    fn list(&self, rel: &str, st: Stat) -> Result<(Rec, Vec<String>), Unsafe> {
        self.trust(rel, &st)?;
        let mut rec =
            Rec { path: rel.to_string(), nested: false, safe: st.safe(self.t0), st, gi: None, files: String::new() };
        let mut dirs = Vec::new();
        let Ok(rd) = fs::read_dir(crate::bstr::join(self.root, rel)) else { return Ok((rec, dirs)) };
        let mut ents = Vec::new();
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let name = walk::name_of(&e.file_name());
            ents.push((name, ft));
        }
        ents.sort_unstable_by(|a, b| crate::bstr::cmp(&a.0, &b.0));
        // The .gitignore first: stat'd before the matcher reads it (it reads
        // a directory's rules when it first tests a path below it).
        if let Some((_, ft)) = ents.iter().find(|(n, _)| n == ".gitignore") {
            if ft.is_symlink() {
                return Err(Unsafe);
            }
            if !rel.is_empty() {
                if let Some(g) = self.lstat(&join(rel, ".gitignore")) {
                    rec.gi = Some((g, g.safe(self.t0)));
                }
            }
        }
        for (name, ft) in ents {
            if name == ".git" && ft.is_symlink() {
                return Err(Unsafe); // a dangling .git that may start to resolve
            }
            if ALWAYS_IGNORE.contains(&name.as_str()) {
                continue;
            }
            let child = join(rel, &name);
            if ft.is_dir() {
                if !self.dir_ignored(&name, &child) {
                    dirs.push(child);
                }
            } else if !ft.is_symlink() {
                if let Some(gi) = &self.gi {
                    if gi.is_ignored(&child, false) {
                        continue;
                    }
                }
                rec.files.push_str(&name);
                rec.files.push('\0');
            }
        }
        Ok((rec, dirs))
    }
}

/// The root's `.gitignore`, stat'd before `Matcher::load` reads it.
fn root_gitignore(root: &Path, t0: i64) -> Result<Option<(Stat, bool)>, Unsafe> {
    match fs::symlink_metadata(root.join(".gitignore")) {
        Ok(m) if m.file_type().is_symlink() => Err(Unsafe),
        Ok(m) => {
            let s = Stat::of(&m);
            Ok(Some((s, s.safe(t0))))
        }
        Err(_) => Ok(None),
    }
}

fn full_walk(root: &Path) -> Result<Vec<Rec>, Unsafe> {
    let t0 = now_ns();
    let Some(st) = fs::symlink_metadata(root).ok().map(|m| Stat::of(&m)) else { return Ok(vec![]) };
    let rgi = root_gitignore(root, t0)?;
    let w = Walk::new(root, t0);
    let mut out = Vec::new();
    w.subtree("", st, &mut out)?;
    if let Some(r) = out.first_mut() {
        r.gi = rgi;
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

enum Refresh {
    Same,
    Changed(Vec<Rec>),
    FullWalk,
}

/// Check every record against the file system; re-list what moved.
fn refresh(root: &Path, old: &[Rec]) -> Result<Refresh, Unsafe> {
    let t0 = now_ns();
    if old.first().is_none_or(|r| !r.path.is_empty()) {
        return Ok(Refresh::FullWalk);
    }
    // Every .gitignore as recorded, and observed safely: else the rules may
    // have changed anywhere.
    for r in old {
        if let Some((g, safe)) = r.gi {
            let now =
                fs::symlink_metadata(crate::bstr::join(root, &r.path).join(".gitignore")).ok().map(|m| Stat::of(&m));
            if !safe || now != Some(g) {
                return Ok(Refresh::FullWalk);
            }
        }
    }
    let cur = par_map(old, |r| {
        fs::symlink_metadata(crate::bstr::join(root, &r.path)).ok().filter(|m| m.is_dir()).map(|m| Stat::of(&m))
    });
    if old.iter().zip(&cur).all(|(r, c)| r.safe && *c == Some(r.st)) {
        return Ok(Refresh::Same);
    }
    let w = Walk::new(root, t0);
    let known = |p: &str| old.binary_search_by(|r| r.path.as_str().cmp(p)).is_ok();
    let mut out: Vec<Rec> = Vec::with_capacity(old.len() + 16);
    // Directories whose old subtree is dropped. Not a prefix range: in path
    // order "a" < "a-b" < "a/x", so each record checks its ancestors.
    let mut dead: HashSet<String> = HashSet::new();
    let is_dead = |dead: &HashSet<String>, p: &str| {
        !dead.is_empty() && p.char_indices().any(|(i, ch)| ch == '/' && dead.contains(&p[..i]))
    };
    for (r, c) in old.iter().zip(cur) {
        if is_dead(&dead, &r.path) {
            continue;
        }
        let Some(c) = c else {
            if r.path.is_empty() {
                return Ok(Refresh::FullWalk);
            }
            dead.insert(r.path.clone()); // gone, or no longer a directory
            continue;
        };
        if r.safe && c == r.st {
            out.push(r.clone());
            continue;
        }
        if !r.path.is_empty() {
            if w.nested(&r.path)? {
                w.trust(&r.path, &c)?;
                out.push(Rec {
                    path: r.path.clone(),
                    nested: true,
                    safe: c.safe(t0),
                    st: c,
                    gi: None,
                    files: String::new(),
                });
                dead.insert(r.path.clone());
                continue;
            }
            if r.nested {
                // No longer a nested repo: walk into it.
                w.subtree(&r.path, c, &mut out)?;
                dead.insert(r.path.clone());
                continue;
            }
        }
        // An entered directory that moved: list it again. Its known child
        // directories are checked by their own records (later in path
        // order); new ones are walked here.
        let (mut rec, dirs) = w.list(&r.path, c)?;
        if r.path.is_empty() {
            rec.gi = root_gitignore(root, t0)?;
        }
        if rec.gi.map(|g| g.0) != r.gi.map(|g| g.0) {
            return Ok(Refresh::FullWalk);
        }
        rec.gi = r.gi;
        out.push(rec);
        for d in dirs {
            if !known(&d) {
                w.child_dir(&d, &mut out)?;
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Refresh::Changed(out))
}

// ------------------------------------------------------------ snapshot file

fn put_u64(b: &mut Vec<u8>, v: u64) {
    b.extend_from_slice(&v.to_le_bytes());
}

fn put_str(b: &mut Vec<u8>, s: &str) {
    b.extend_from_slice(&(s.len() as u32).to_le_bytes());
    b.extend_from_slice(s.as_bytes());
}

fn put_stat(b: &mut Vec<u8>, s: &Stat) {
    put_u64(b, s.dev);
    put_u64(b, s.ino);
    put_u64(b, s.size);
    put_u64(b, s.mtime as u64);
    put_u64(b, s.ctime as u64);
}

/// Checksum: the snapshot is written without fsync, so a torn file must
/// not parse. Word-wise (the index's path hasher), seeded with the length.
fn fnv(b: &[u8]) -> u64 {
    use std::hash::Hasher;
    let mut h = crate::index::PathHasher::default();
    h.write_usize(b.len());
    h.write(b);
    h.finish()
}

fn encode(root: &Path, uid: u32, recs: &[Rec]) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    let mut b = Vec::with_capacity(64 + recs.iter().map(|r| 64 + r.path.len() + r.files.len()).sum::<usize>());
    b.extend_from_slice(MAGIC);
    put_u64(&mut b, uid as u64);
    b.extend_from_slice(&(root.as_os_str().len() as u32).to_le_bytes());
    b.extend_from_slice(root.as_os_str().as_bytes());
    put_u64(&mut b, recs.len() as u64);
    for r in recs {
        put_str(&mut b, &r.path);
        b.push(
            r.nested as u8 | (r.safe as u8) << 1 | (r.gi.is_some() as u8) << 2 | (r.gi.is_some_and(|g| g.1) as u8) << 3,
        );
        put_stat(&mut b, &r.st);
        if let Some((g, _)) = &r.gi {
            put_stat(&mut b, g);
        }
        put_str(&mut b, &r.files);
    }
    let h = fnv(&b);
    put_u64(&mut b, h);
    b
}

struct Rd<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.i..self.i.checked_add(n)?)?;
        self.i += n;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn str(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
    fn stat(&mut self) -> Option<Stat> {
        Some(Stat {
            dev: self.u64()?,
            ino: self.u64()?,
            size: self.u64()?,
            mtime: self.u64()? as i64,
            ctime: self.u64()? as i64,
        })
    }
}

fn decode(root: &Path, uid: u32, b: &[u8]) -> Option<Vec<Rec>> {
    use std::os::unix::ffi::OsStrExt;
    if b.len() < MAGIC.len() + 8 || &b[..MAGIC.len()] != MAGIC {
        return None;
    }
    let (body, sum) = b.split_at(b.len() - 8);
    if fnv(body).to_le_bytes() != sum {
        return None;
    }
    let mut r = Rd { b: body, i: MAGIC.len() };
    if r.u64()? != uid as u64 {
        return None;
    }
    let n = r.u32()? as usize;
    if r.take(n)? != root.as_os_str().as_bytes() {
        return None;
    }
    let n = r.u64()? as usize;
    let mut recs = Vec::with_capacity(n.min(1 << 20));
    for _ in 0..n {
        let path = r.str()?;
        let fl = r.take(1)?[0];
        let st = r.stat()?;
        let gi = if fl & 4 != 0 { Some((r.stat()?, fl & 8 != 0)) } else { None };
        let files = r.str()?;
        if !files.is_empty() && !files.ends_with('\0') {
            return None;
        }
        recs.push(Rec { path, nested: fl & 1 != 0, safe: fl & 2 != 0, st, gi, files });
    }
    if r.i != body.len() || !recs.windows(2).all(|w| w[0].path < w[1].path) {
        return None;
    }
    Some(recs)
}

fn euid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

fn write_snap(rnav_dir: &Path, body: &[u8]) {
    use std::io::Write;
    let tmp = rnav_dir.join(format!("{}.{}.{}.tmp", SNAP_FILE, std::process::id(), now_ns() % 1_000_000_007));
    let ok = (|| {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(body)?;
        drop(f);
        fs::rename(&tmp, rnav_dir.join(SNAP_FILE))
    })();
    if ok.is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

/// Every file the repo walk (`walk::Walker`) would admit now, with its
/// lstat, in no particular order; `keep` filters by path before any file is
/// stat'd. None when no snapshot can be used (the caller walks).
pub fn admitted(root: &Path, rnav_dir: &Path, keep: &(dyn Fn(&str) -> bool + Sync)) -> Option<Vec<Admitted>> {
    // The root's file system, checked on every query (one statfs): a repo on
    // a file system not known to keep directory times walks, whatever an
    // older snapshot says. File systems mounted below it are checked as the
    // walk records their directories (Walk::trust).
    if !trusted_fs(root) {
        trace("fs");
        return None;
    }
    let uid = euid();
    let old = crate::fsx::read(rnav_dir.join(SNAP_FILE)).ok().and_then(|b| decode(root, uid, &b));
    mark("walk cache: snapshot read");
    let out = match old.as_deref().and_then(|o| unchanged(root, o, keep)) {
        Some(out) => {
            trace("same");
            out
        }
        None => {
            let recs = current(root, rnav_dir, uid, old)?;
            mark("walk cache: snapshot checked");
            stat_files(root, &recs, keep)
        }
    };
    mark("walk cache: files stat'd");
    if std::env::var_os("RNAV_RS_WALKCHECK").is_some_and(|v| v == "1") {
        check_against_walk(root, &out, keep);
    }
    Some(out)
}

/// Whether the file system holding `p` is one where the freshness argument
/// holds (walkcache.rs, "Which file systems"): a local file system that
/// moves a directory's mtime and ctime on every entry it adds, removes or
/// renames, in the same clock the cache reads. Anything else, or a statfs
/// that fails, is untrusted and walks.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn trusted_fs(p: &Path) -> bool {
    // statfs(2) f_type magics (linux/magic.h).
    const EXT234: u32 = 0xEF53;
    const XFS: u32 = 0x5846_5342;
    const BTRFS: u32 = 0x9123_683E;
    const TMPFS: u32 = 0x0102_1994;
    const OVERLAYFS: u32 = 0x794C_7630;
    const F2FS: u32 = 0xF2F5_2010;
    const ZFS: u32 = 0x2FC1_2FC1;
    match statfs(p) {
        // f_type is a long (an int on some 32-bit ABIs): the magics fit in 32 bits.
        Some(st) => matches!(st.f_type as u32, EXT234 | XFS | BTRFS | TMPFS | OVERLAYFS | F2FS | ZFS),
        None => false,
    }
}

#[cfg(target_os = "macos")]
fn trusted_fs(p: &Path) -> bool {
    let Some(st) = statfs(p) else { return false };
    // SAFETY: f_fstypename is a NUL-terminated name within its array.
    let name = unsafe { std::ffi::CStr::from_ptr(st.f_fstypename.as_ptr()) };
    matches!(name.to_bytes(), b"apfs" | b"hfs")
}

/// Other Unix systems: not examined; walk.
#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
fn trusted_fs(_: &Path) -> bool {
    false
}

#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
fn statfs(p: &Path) -> Option<libc::statfs> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: a NUL-terminated path and a valid out-pointer.
    (unsafe { libc::statfs(c.as_ptr(), &mut st) } == 0).then_some(st)
}

/// The admitted files of up-to-date records, each lstat'd by path.
fn stat_files(root: &Path, recs: &[Rec], keep: &(dyn Fn(&str) -> bool + Sync)) -> Vec<Admitted> {
    let mut paths = Vec::new();
    for r in recs {
        if r.nested {
            continue;
        }
        for f in r.names() {
            let p = join(&r.path, f);
            if keep(&p) {
                paths.push(p);
            }
        }
    }
    let stats = par_map(&paths, |p| fs::symlink_metadata(crate::bstr::join(root, p)).ok());
    paths
        .into_iter()
        .zip(stats)
        .filter_map(|(rel, md)| {
            let md = md?;
            (md.len() <= MAX_SIZE).then(|| Admitted {
                rel,
                size: md.len(),
                mtime: md.mtime() * 1_000_000_000 + md.mtime_nsec(),
            })
        })
        .collect()
}

/// The common case in one pass: when every record holds (each `.gitignore`
/// and each directory as recorded, observed safely), the admitted files,
/// stat'd by name through each directory's fd (no path resolution per
/// file). None when anything moved: `current` then re-checks properly.
fn unchanged(root: &Path, old: &[Rec], keep: &(dyn Fn(&str) -> bool + Sync)) -> Option<Vec<Admitted>> {
    use std::os::unix::ffi::OsStrExt;
    if old.first().is_none_or(|r| !r.path.is_empty()) {
        return None;
    }
    for r in old {
        if let Some((g, safe)) = r.gi {
            let now =
                fs::symlink_metadata(crate::bstr::join(root, &r.path).join(".gitignore")).ok().map(|m| Stat::of(&m));
            if !safe || now != Some(g) {
                return None;
            }
        }
    }
    let per = par_map(old, |r| -> Option<Vec<Admitted>> {
        if !r.safe {
            return None;
        }
        let path = std::ffi::CString::new(crate::bstr::join(root, &r.path).as_os_str().as_bytes()).ok()?;
        #[cfg(target_os = "linux")]
        let mode = libc::O_PATH;
        #[cfg(not(target_os = "linux"))]
        let mode = libc::O_RDONLY;
        // SAFETY: a NUL-terminated path; the fd is closed below.
        let fd = unsafe { libc::open(path.as_ptr(), mode | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        let res = (|| {
            let st = fstatat(fd, None)?;
            if st != r.st {
                return None;
            }
            let mut out = Vec::new();
            if r.nested {
                return Some(out);
            }
            for f in r.names() {
                let rel = join(&r.path, f);
                if !keep(&rel) {
                    continue;
                }
                let Ok(name) = std::ffi::CString::new(crate::bstr::dec(f).into_owned()) else { continue };
                if let Some(s) = fstatat(fd, Some(&name)) {
                    if s.size <= MAX_SIZE {
                        out.push(Admitted { rel, size: s.size, mtime: s.mtime });
                    }
                }
            }
            Some(out)
        })();
        // SAFETY: fd is ours and open.
        unsafe { libc::close(fd) };
        res
    });
    let mut out = Vec::new();
    for p in per {
        out.extend(p?);
    }
    Some(out)
}

/// fstat(fd), or fstatat(fd, name, AT_SYMLINK_NOFOLLOW): lstat's answer.
fn fstatat(fd: i32, name: Option<&std::ffi::CStr>) -> Option<Stat> {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: fd is open, name NUL-terminated, st a valid out-pointer.
    let rc = unsafe {
        match name {
            None => libc::fstat(fd, &mut st),
            Some(n) => libc::fstatat(fd, n.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW),
        }
    };
    if rc != 0 {
        return None;
    }
    Some(Stat {
        dev: st.st_dev as u64,
        ino: st.st_ino as u64,
        size: st.st_size as u64,
        mtime: st.st_mtime as i64 * 1_000_000_000 + st.st_mtime_nsec as i64,
        ctime: st.st_ctime as i64 * 1_000_000_000 + st.st_ctime_nsec as i64,
    })
}

/// The snapshot's records, brought up to date (and rewritten when anything
/// changed); None when there is nothing safe to use.
fn current(root: &Path, rnav_dir: &Path, uid: u32, old: Option<Vec<Rec>>) -> Option<Vec<Rec>> {
    let (fresh, how) = match old.as_deref().map(|o| refresh(root, o)) {
        Some(Ok(Refresh::Same)) => {
            trace("same");
            return old;
        }
        Some(Ok(Refresh::Changed(recs))) => (Ok(recs), "changed"),
        Some(Err(Unsafe)) => (Err(Unsafe), "unsafe"),
        Some(Ok(Refresh::FullWalk)) => (full_walk(root), "full"),
        None => (full_walk(root), "new"),
    };
    match fresh {
        Ok(recs) => {
            trace(how);
            write_snap(rnav_dir, &encode(root, uid, &recs));
            Some(recs)
        }
        Err(Unsafe) => {
            trace("unsafe");
            let _ = fs::remove_file(rnav_dir.join(SNAP_FILE));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_systems() {
        // Pseudo file systems never qualify; nor does a path that is not there.
        #[cfg(target_os = "macos")]
        assert!(!trusted_fs(Path::new("/dev"))); // devfs
        #[cfg(target_os = "linux")]
        assert!(!trusted_fs(Path::new("/proc")) && !trusted_fs(Path::new("/sys")));
        assert!(!trusted_fs(Path::new("/nonexistent/rnav-walkcache")));
    }

    #[test]
    fn round_trip() {
        let st = Stat { dev: 1, ino: 2, size: 3, mtime: 4, ctime: -5 };
        let recs = vec![
            Rec { path: "".into(), nested: false, safe: true, st, gi: Some((st, false)), files: "a\0".into() },
            Rec { path: "d".into(), nested: true, safe: false, st, gi: None, files: String::new() },
        ];
        let b = encode(Path::new("/r"), 7, &recs);
        let back = decode(Path::new("/r"), 7, &b).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].gi, Some((st, false)));
        assert!(back[1].nested && !back[1].safe);
        assert!(decode(Path::new("/r"), 8, &b).is_none());
        assert!(decode(Path::new("/x"), 7, &b).is_none());
        assert!(decode(Path::new("/r"), 7, &b[..b.len() - 1]).is_none());
    }
}
