//! Index-driven search's file set: `walk.RepoFiles`'s answer, at query time,
//! without walking the repo (docs/port/SPIKE-step2-files.md, "Freshness").
//!
//! Go's `files` walks the whole tree on every query, so what it searches is
//! the file system as it is at that moment; the trigram index only prunes,
//! and `ContentFilter` re-stats every indexed file so a stale index never
//! hides a hit. This module answers the same question, "which files would
//! the walk admit now", from a snapshot of the last walk (`rs-walk.snap` in
//! the index dir, a Rust-only cache Go never reads), checked per query:
//!
//! - Every directory the walk entered is recorded with its (dev, ino, ctime,
//!   mtime), stat'd *before* its readdir, and its eligible files (not
//!   ignored by name or `.gitignore`, not a symlink, not a directory).
//!   Adding, removing or renaming an entry, or a chmod, moves the directory's
//!   ctime; so an unchanged stat means an unchanged listing. A directory
//!   whose times are within `SLACK` of when it was observed is "racy" (a
//!   change in the same clock tick would leave its stat as recorded) and is
//!   re-listed on every query until it is observed safely.
//! - Nested repos (a directory with `.git`) are recorded with their stat
//!   too: creating or removing `.git` moves it.
//! - Each `.gitignore` that exists in an entered directory is recorded with
//!   its stat (taken before the walk's matcher reads it). Any change, and any
//!   `.gitignore` appearing or disappearing, sends the query to a full walk:
//!   the rules of the whole tree may have changed.
//! - Files: the walk admits an eligible file when lstat says it is at most
//!   1 MiB, which can change in place; every eligible file is lstat'd per
//!   query (that stat is also `ContentFilter`'s mtime/size check).
//! - Where these rules cannot see a change (a `.git` or `.gitignore` that is
//!   a symlink) no snapshot is kept and every query walks. Names that are not
//!   UTF-8 are recorded like any other (`bstr`-encoded; snap.rs).
//!
//! The query then re-lists only the directories whose stat moved, reusing
//! the records of the rest, and rewrites the snapshot when anything changed.
//! Snapshots are self-validating (each record carries what it was observed
//! with), so concurrent writers are harmless: the last rename wins.
//!
//! # Which file systems
//!
//! The argument needs two things of the file system, and nothing else is
//! assumed: (1) every entry added, removed or renamed in a directory moves
//! that directory's mtime and ctime, at once and as any later stat sees it;
//! (2) those times come from the clock `SLACK` is measured against (no more
//! than `SLACK` behind it). ctime matters because nothing can set it: a tool
//! that puts a directory's mtime back after changing it (tar does) still
//! moves its ctime. Where either is unknown, the cache is off and every query
//! walks, as Go does. The root's file system is checked on every query (one
//! statfs); a file system mounted inside the repo is checked when the walk
//! first records a directory on it (once per st_dev), and an untrusted one
//! turns the snapshot off.
//!
//! - **Linux** (statfs f_type): ext2/3/4, xfs, btrfs, tmpfs, f2fs, zfs and
//!   overlayfs are trusted. They are local and update a directory's mtime and
//!   ctime in the operation itself (create, unlink, rename, link, mkdir,
//!   rmdir), with nanosecond fields filled from the kernel's coarse clock (a
//!   tick, or multigrain stamps on 6.x), well inside `SLACK`. overlayfs
//!   copies a directory up before changing an entry in it and reports the
//!   upper directory's times from then on, so the change moves them too.
//!   Everything else walks, notably: NFS (the client serves stats from its
//!   attribute cache, 30–60 s for directories by default, while another
//!   client or the server changes the listing; times are the server's
//!   clock), CIFS/SMB (server times, client caching), every FUSE file system
//!   (sshfs, the virtiofs/gRPC-FUSE bind mounts of Docker Desktop, cloud
//!   buckets: times may be cached or made up), 9p (WSL's `/mnt/c`), vfat and
//!   exfat (2 s times, no real ctime), ntfs3, ecryptfs and anything not
//!   examined.
//! - **macOS** (statfs f_fstypename): apfs and hfs are trusted (local,
//!   POSIX directory times; HFS+ keeps whole seconds, inside `SLACK`).
//!   smbfs, nfs, msdos, exfat, webdav, macFUSE and the rest walk.
//! - **Windows**: off; every query walks. NTFS does move a directory's
//!   LastWriteTime on entry changes, and ChangeTime (FILE_BASIC_INFO) and the
//!   file index can stand in for ctime and dev/ino, but: FAT32 and exFAT keep
//!   no directory times worth the name, SMB shares answer from the redirector's
//!   directory and file-info caches (10 s by default), so a volume allow-list
//!   would be needed as on Unix; none of it is in stable std (own FFI); and
//!   the design's floor, one lstat per file per query, is a handle open per
//!   file there (CreateFileW, GetFileInformationByHandle, CloseHandle, plus
//!   filter drivers such as Defender), where the walk it replaces gets every
//!   entry's size and times in bulk from the directory listing. So the cache
//!   is not expected to beat the walk on Windows without another design, and
//!   no Windows host was available to measure or check it.
//! - Other Unix systems: not examined; walk.
use crate::walk;
use std::fs;
use std::path::Path;

#[cfg(unix)]
mod snap;

/// An admitted file: repo-relative path and its lstat (size, mtime ns).
pub struct Admitted {
    pub rel: String,
    pub size: u64,
    pub mtime: i64,
}

/// Every file `walk.RepoFiles(root)` would admit now, with its lstat, in no
/// particular order; `keep` filters by path before any file is stat'd. None
/// when no snapshot can be used (the caller walks).
pub fn admitted(root: &Path, rnav_dir: &Path, keep: &(dyn Fn(&str) -> bool + Sync)) -> Option<Vec<Admitted>> {
    #[cfg(unix)]
    {
        snap::admitted(root, rnav_dir, keep)
    }
    #[cfg(not(unix))]
    {
        let _ = (root, rnav_dir, keep);
        trace("off");
        None
    }
}

/// `f` over `items` on a few threads (the stats are syscall-bound), in order.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let n = walk::num_cpu().clamp(4, 16);
    if items.len() < 256 {
        return items.iter().map(&f).collect();
    }
    let chunk = items.len().div_ceil(n);
    std::thread::scope(|s| {
        let hs: Vec<_> = items.chunks(chunk).map(|c| s.spawn(|| c.iter().map(&f).collect::<Vec<R>>())).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

/// RNAV_RS_TIMING=1 (benchmarks): elapsed ms since the first mark, per
/// phase, on stderr.
pub fn mark(phase: &str) {
    use std::sync::OnceLock;
    static T: OnceLock<Option<std::time::Instant>> = OnceLock::new();
    let t =
        T.get_or_init(|| std::env::var_os("RNAV_RS_TIMING").is_some_and(|v| v == "1").then(std::time::Instant::now));
    if let Some(t) = t {
        eprintln!("rnav timing: {:8.2} ms  {phase}", t.elapsed().as_secs_f64() * 1e3);
    }
}

/// RNAV_RS_WALKTRACE=<file> (tests, benchmarks): one line per query saying
/// how the file set was found: same (every record held), changed (some
/// directories re-listed), full or new (a full walk), unsafe (no snapshot:
/// the caller walks).
fn trace(how: &str) {
    use std::io::Write;
    if let Some(p) = std::env::var_os("RNAV_RS_WALKTRACE") {
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = writeln!(f, "{how}");
        }
    }
}

/// RNAV_RS_WALKCHECK=1 (tests): the answer must equal a real walk's.
#[cfg(unix)]
fn check_against_walk(root: &Path, got: &[Admitted], keep: &(dyn Fn(&str) -> bool + Sync)) {
    let mut want: Vec<String> = walk::Walker::new(root).collect().into_iter().filter(|p| keep(p)).collect();
    let mut have: Vec<String> = got.iter().map(|a| a.rel.clone()).collect();
    want.sort();
    have.sort();
    if want != have {
        let extra: Vec<_> = have.iter().filter(|p| want.binary_search(p).is_err()).take(5).collect();
        let missing: Vec<_> = want.iter().filter(|p| have.binary_search(p).is_err()).take(5).collect();
        eprintln!("rnav: RNAV_RS_WALKCHECK: walk cache differs from the walk: extra {:?} missing {:?}", extra, missing);
        std::process::exit(99);
    }
}
