//! The filesystem calls whose shape differs by OS, each doing what Go's os,
//! internal/atomic and codeindex/store do on that OS (docs/port/README.md,
//! "Platforms"):
//!
//! - permission bits (`0o600`, `0o700`, `0o644`) on Unix; ignored on Windows,
//!   as Go ignores them there;
//! - reading the index: a read-only mmap on Unix (store/mmap_unix.go); a
//!   plain read on Windows (store/mmap_windows.go), because a mapped section
//!   would make the writer's rename over the file fail;
//! - mtimes as Go's ModTime().UnixNano() (Windows: FILETIME, 100 ns);
//! - positional reads and writes (pread/pwrite; seek_read/seek_write);
//! - atomic.Rename: os.Rename as Go makes it (Unix: EEXIST over a directory;
//!   Windows: MoveFileExW on long-path-prefixed names, not std's POSIX-
//!   semantics fallback), and on Windows a rename over a file another process
//!   has open is retried with Go's backoff (rename_windows.go: errors 5, 32,
//!   33). The index writer and the edit transaction both use it.

use std::fs;
use std::io;
use std::path::Path;

/// os.MkdirAll(dir, perm).
pub fn mkdir_all(dir: &Path, mode: u32) -> io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    b.create(dir)
}

/// os.Open(path): read-only. On Windows Go's syscall.Open adds
/// FILE_FLAG_BACKUP_SEMANTICS to every read-only open, so a directory opens
/// and the read that follows fails (ERROR_INVALID_FUNCTION, "Incorrect
/// function."), where std's open fails first ("Access is denied."). Every
/// read-only open of a path that may name a directory goes through here.
pub fn open(path: impl AsRef<Path>) -> io::Result<fs::File> {
    let mut o = fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        o.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    o.open(path)
}

/// os.ReadFile(path): `open` and a read to the end. A directory fails in the
/// read on every OS, as in Go (Unix: EISDIR; Windows: see `open`).
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut f = open(path)?;
    // Sized from the file's length, as std::fs::read does (the walk reads
    // every file through here).
    let mut v = Vec::with_capacity(f.metadata().map_or(0, |m| m.len() as usize));
    f.read_to_end(&mut v)?;
    Ok(v)
}

/// os.MkdirAll(dir, 0o700).
pub fn mkdir_all_private(dir: &Path) -> io::Result<()> {
    mkdir_all(dir, 0o700)
}

/// Sets the permission bits an `os.OpenFile(..., perm)` creates with.
pub fn with_mode(o: &mut fs::OpenOptions, mode: u32) -> &mut fs::OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    o
}

/// os.WriteFile's open (`O_WRONLY|O_CREATE|O_TRUNC`, perm) when `truncate`,
/// else `O_WRONLY|O_CREATE`.
pub fn create_mode(path: &Path, mode: u32, truncate: bool) -> io::Result<fs::File> {
    let mut o = fs::OpenOptions::new();
    o.write(true).create(true).truncate(truncate);
    with_mode(&mut o, mode).open(path)
}

/// create_mode with 0o600.
pub fn create_private(path: &Path, truncate: bool) -> io::Result<fs::File> {
    create_mode(path, 0o600, truncate)
}

/// os.Chmod(path, 0o600); a no-op on Windows beyond what Go does (Go only
/// toggles the read-only attribute, which 0o600 leaves off).
pub fn chmod_private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// A whole file's bytes for reading: mapped on Unix, read on Windows.
pub enum Mapped {
    #[cfg(unix)]
    Map(memmap2::Mmap),
    #[cfg(not(unix))]
    Buf(Vec<u8>),
}

impl std::ops::Deref for Mapped {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            #[cfg(unix)]
            Mapped::Map(m) => m,
            #[cfg(not(unix))]
            Mapped::Buf(b) => b,
        }
    }
}

/// store.mapReadOnly over the whole file.
pub fn map_read(f: &fs::File) -> io::Result<Mapped> {
    #[cfg(unix)]
    {
        // SAFETY: read-only map of a file rnav replaces only by rename.
        unsafe { memmap2::Mmap::map(f) }.map(Mapped::Map)
    }
    #[cfg(not(unix))]
    {
        use std::io::Read;
        let mut b = Vec::with_capacity(f.metadata().map(|m| m.len() as usize).unwrap_or(0));
        let mut r = f;
        r.read_to_end(&mut b)?;
        Ok(Mapped::Buf(b))
    }
}

/// ModTime().UnixNano().
pub fn mtime_nanos(md: &fs::Metadata) -> i64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        md.mtime() * 1_000_000_000 + md.mtime_nsec()
    }
    #[cfg(not(unix))]
    {
        use std::time::UNIX_EPOCH;
        match md.modified() {
            Ok(t) => match t.duration_since(UNIX_EPOCH) {
                Ok(d) => d.as_nanos() as i64,
                Err(e) => -(e.duration().as_nanos() as i64),
            },
            Err(_) => 0,
        }
    }
}

/// File.ReadAt filling buf.
pub fn read_exact_at(f: &fs::File, buf: &mut [u8], off: u64) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        f.read_exact_at(buf, off)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < buf.len() {
            match f.seek_read(&mut buf[done..], off + done as u64)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                n => done += n,
            }
        }
        Ok(())
    }
}

/// File.WriteAt.
pub fn write_all_at(f: &fs::File, buf: &[u8], off: u64) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        f.write_all_at(buf, off)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < buf.len() {
            match f.seek_write(&buf[done..], off + done as u64)? {
                0 => return Err(io::ErrorKind::WriteZero.into()),
                n => done += n,
            }
        }
        Ok(())
    }
}

/// atomic.Rename: os.Rename (`os_rename`), retried on Windows while another
/// process holds the target (or source) open without FILE_SHARE_DELETE.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let retryable = |e: &io::Error| cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33));
    rename_retry(|| os_rename(from, to), retryable, |ms| std::thread::sleep(std::time::Duration::from_millis(ms)))
}

/// atomic.renameBackoff: about a second in all.
const RENAME_BACKOFF_MS: [u64; 7] = [10, 20, 40, 80, 150, 300, 400];

/// atomic.renameRetry: `op` until it succeeds, fails for good, or the
/// backoff runs out (the last error then).
fn rename_retry<E>(
    mut op: impl FnMut() -> Result<(), E>,
    retryable: impl Fn(&E) -> bool,
    mut sleep: impl FnMut(u64),
) -> Result<(), E> {
    let mut r = op();
    for ms in RENAME_BACKOFF_MS {
        match &r {
            Err(e) if retryable(e) => {}
            _ => return r,
        }
        sleep(ms);
        r = op();
    }
    r
}

/// os.Rename on Unix (os/file_unix.go): a rename over a directory is refused
/// with EEXIST unless the two names are one file (a case-only rename); an
/// error reading `from` then wins.
#[cfg(unix)]
fn os_rename(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    if let Ok(fi) = fs::symlink_metadata(to) {
        if fi.is_dir() {
            let ofi = fs::symlink_metadata(from)?;
            if to.as_os_str() == from.as_os_str() || fi.dev() != ofi.dev() || fi.ino() != ofi.ino() {
                return Err(io::Error::from_raw_os_error(17)); // EEXIST
            }
        }
    }
    fs::rename(from, to)
}

/// os.Rename on Windows (os/file_windows.go): MoveFileExW with
/// MOVEFILE_REPLACE_EXISTING on the fixLongPath'd names. Not std's
/// fs::rename: after ACCESS_DENIED it retries with FileRenameInfoEx (POSIX
/// semantics), which replaces a read-only target, or one open without
/// FILE_SHARE_DELETE, that Go's rename refuses (and atomic.Rename retries).
#[cfg(windows)]
fn os_rename(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }
    let w = |p: &Path| fix_long_path(p).as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (a, b) = (w(from), w(to));
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 1) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// os.fixLongPath (addExtendedPrefix, os/path_windows.go): a name of 248
/// bytes or more (a relative one counted with the working directory) gets
/// the `\\?\` prefix (`\\?\UNC\` for `\\host\share`) on its
/// GetFullPathNameW form; device paths (`\\.\`) are made full but not
/// prefixed; prefixed names and failures are left as they are. Go skips this
/// when its process may use long paths (CanUseLongPaths); a Rust process is
/// not long-path aware, so it always prefixes, which names the same file.
#[cfg(windows)]
fn fix_long_path(p: &Path) -> std::path::PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let w: Vec<u16> = p.as_os_str().encode_wide().collect();
    let sep = |c: u16| c == u16::from(b'\\') || c == u16::from(b'/');
    let q = u16::from(b'?');
    if w.len() >= 4
        && (w[..4] == [u16::from(b'\\'), q, q, u16::from(b'\\')] || (sep(w[0]) && sep(w[1]) && w[2] == q && sep(w[3])))
    {
        return p.to_path_buf();
    }
    // Go's len(path): its WTF-8 bytes (a lone surrogate is 3).
    let s = crate::bstr::from_path(p);
    let mut n = p.as_os_str().as_encoded_bytes().len();
    if !crate::gopath::OS.is_abs(&s) {
        n += std::env::current_dir().map(|d| d.as_os_str().as_encoded_bytes().len()).unwrap_or(0) + 1;
    }
    if n < 248 {
        return p.to_path_buf();
    }
    let two = w.len() >= 2 && sep(w[0]) && sep(w[1]);
    let device = two && w.len() >= 4 && w[2] == u16::from(b'.') && sep(w[3]);
    let Ok(full) = std::path::absolute(p) else { return p.to_path_buf() }; // GetFullPathNameW
    let fw: Vec<u16> = full.as_os_str().encode_wide().collect();
    let out: Vec<u16> = if device {
        fw
    } else if two {
        "\\\\?\\UNC".encode_utf16().chain(fw[1..].iter().copied()).collect()
    } else {
        "\\\\?\\".encode_utf16().chain(fw.iter().copied()).collect()
    };
    std::ffi::OsString::from_wide(&out).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapped_read_and_positional_io() {
        let dir = std::env::temp_dir().join(format!("rnav-fsx-{}", std::process::id()));
        mkdir_all_private(&dir).unwrap();
        let p = dir.join("f");
        fs::write(&p, b"0123456789").unwrap();
        let f = fs::OpenOptions::new().read(true).write(true).open(&p).unwrap();
        assert_eq!(&*map_read(&f).unwrap(), b"0123456789");
        write_all_at(&f, b"ab", 4).unwrap();
        let mut b = [0u8; 4];
        read_exact_at(&f, &mut b, 3).unwrap();
        assert_eq!(&b, b"3ab6");
        let q = dir.join("g");
        rename(&p, &q).unwrap();
        assert!(mtime_nanos(&fs::metadata(&q).unwrap()) > 0);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Go's TestAddExtendedPrefix (os/path_windows_test.go), same cases and
    /// substitutions.
    #[cfg(windows)]
    #[test]
    fn fix_long_path_matches_go() {
        let cwd = std::env::current_dir().unwrap().to_string_lossy().into_owned();
        let drive = cwd[..2].to_lowercase();
        let cwd = cwd[3..].to_lowercase();
        let very_long = format!("l{}ng", "o".repeat(500));
        let cases = [
            (r"C:\long\foo.txt", r"\\?\C:\long\foo.txt"),
            (r"C:/long/foo.txt", r"\\?\C:\long\foo.txt"),
            (r"C:\\\long///foo.txt", r"\\?\C:\long\foo.txt"),
            (r"C:\long\.\foo.txt", r"\\?\C:\long\foo.txt"),
            (r"C:\long\..\foo.txt", r"\\?\C:\foo.txt"),
            (r"C:\long\..\..\foo.txt", r"\\?\C:\foo.txt"),
            (r"C:long\foo.txt", r"\\?\C:\cwd\long\foo.txt"),
            (r"C:long/foo.txt", r"\\?\C:\cwd\long\foo.txt"),
            (r"C:long///foo.txt", r"\\?\C:\cwd\long\foo.txt"),
            (r"C:long\.\foo.txt", r"\\?\C:\cwd\long\foo.txt"),
            (r"C:long\..\foo.txt", r"\\?\C:\cwd\foo.txt"),
            (r"\long\foo.txt", r"\\?\C:\long\foo.txt"),
            (r"/long/foo.txt", r"\\?\C:\long\foo.txt"),
            (r"\long///foo.txt", r"\\?\C:\long\foo.txt"),
            (r"\long\.\foo.txt", r"\\?\C:\long\foo.txt"),
            (r"\long\..\foo.txt", r"\\?\C:\foo.txt"),
            (r"long\foo.txt", r"\\?\C:\cwd\long\foo.txt"),
            (r"long/foo.txt", r"\\?\C:\cwd\long\foo.txt"),
            (r"long///foo.txt", r"\\?\C:\cwd\long\foo.txt"),
            (r"long\.\foo.txt", r"\\?\C:\cwd\long\foo.txt"),
            (r"long\..\foo.txt", r"\\?\C:\cwd\foo.txt"),
            (r".\long\foo.txt", r"\\?\C:\cwd\long\foo.txt"),
            (r"\\srv\share\long", r"\\?\UNC\srv\share\long"),
            (r"//srv/share/long", r"\\?\UNC\srv\share\long"),
            (r"/\srv/share/long", r"\\?\UNC\srv\share\long"),
            (r"\\srv\share\long\", r"\\?\UNC\srv\share\long\"),
            (r"\\srv\share\bar\.\long", r"\\?\UNC\srv\share\bar\long"),
            (r"\\srv\share\bar\..\long", r"\\?\UNC\srv\share\long"),
            (r"\\srv\share\bar\..\..\long", r"\\?\UNC\srv\share\long"),
            (r"\\.\C:\long\foo.txt", r"\\.\C:\long\foo.txt"),
            (r"//./C:/long/foo.txt", r"\\.\C:\long\foo.txt"),
            (r"/\./C:/long/foo.txt", r"\\.\C:\long\foo.txt"),
            (r"\\.\C:\long///foo.txt", r"\\.\C:\long\foo.txt"),
            (r"\\.\C:\long\.\foo.txt", r"\\.\C:\long\foo.txt"),
            (r"\\.\C:\long\..\foo.txt", r"\\.\C:\foo.txt"),
            (r"C:\short.txt", r"C:\short.txt"),
            (r"C:\", r"C:\"),
            (r"C:", r"C:"),
            (r"\\srv\path", r"\\srv\path"),
            (r"long.txt", r"\\?\C:\cwd\long.txt"),
            (r"C:long.txt", r"\\?\C:\cwd\long.txt"),
            (r"C:\long\.\bar\baz", r"\\?\C:\long\bar\baz"),
            (r"C:long\.\bar\baz", r"\\?\C:\cwd\long\bar\baz"),
            (r"C:\long\..\bar\baz", r"\\?\C:\bar\baz"),
            (r"C:long\..\bar\baz", r"\\?\C:\cwd\bar\baz"),
            (r"C:\long\foo\\bar\.\baz\\", r"\\?\C:\long\foo\bar\baz\"),
            (r"C:\long\..", r"\\?\C:\"),
            (r"C:\.\long\..\.", r"\\?\C:\"),
            (r"\\?\C:\long\foo.txt", r"\\?\C:\long\foo.txt"),
            (r"\\?\C:\long/foo.txt", r"\\?\C:\long/foo.txt"),
        ];
        for (inp, want) in cases {
            let inp = inp.replace("long", &very_long).to_lowercase().replace("c:", &drive);
            let want = want.replace("long", &very_long).to_lowercase().replace("c:", &drive).replace("cwd", &cwd);
            let got = fix_long_path(Path::new(&inp)).to_string_lossy().to_lowercase();
            assert_eq!(got, want, "fix_long_path({})", inp.replace(&very_long, "long"));
        }
    }

    /// Go's os.Rename refuses what std's POSIX-semantics fallback would do:
    /// replacing a read-only target, or one open without FILE_SHARE_DELETE
    /// (atomic.Rename retries those for ~1 s, then gives up with the error).
    /// A name past MAX_PATH renames (the `\\?\` prefix).
    #[cfg(windows)]
    #[test]
    fn rename_as_go_on_windows() {
        let dir = std::env::temp_dir().join(format!("rnav-fsx-win-{}", std::process::id()));
        mkdir_all_private(&dir).unwrap();
        let (a, b) = (dir.join("a"), dir.join("b"));
        fs::write(&a, b"new").unwrap();
        fs::write(&b, b"old").unwrap();
        let mut perm = fs::metadata(&b).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&b, perm.clone()).unwrap();
        assert_eq!(rename(&a, &b).unwrap_err().raw_os_error(), Some(5));
        assert_eq!(fs::read(&b).unwrap(), b"old");
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        fs::set_permissions(&b, perm).unwrap();
        {
            use std::os::windows::fs::OpenOptionsExt;
            let _held = fs::OpenOptions::new().read(true).share_mode(1 | 2).open(&b).unwrap(); // no FILE_SHARE_DELETE
            assert!(rename(&a, &b).is_err());
        }
        rename(&a, &b).unwrap();
        assert_eq!(fs::read(&b).unwrap(), b"new");
        let deep = dir.join("d".repeat(200)).join("e".repeat(200));
        mkdir_all_private(&deep).unwrap_or_else(|_| fs::create_dir_all(fix_long_path(&deep)).unwrap());
        rename(&b, &deep.join("c")).unwrap();
        assert_eq!(fs::read(fix_long_path(&deep.join("c"))).unwrap(), b"new");
        let _ = fs::remove_dir_all(fix_long_path(&dir));
    }

    /// internal/atomic rename_test.go: TestRenameRetry_*.
    #[test]
    fn rename_retry_backoff() {
        let (mut calls, mut slept) = (0, 0);
        let r: Result<(), &str> = rename_retry(
            || {
                calls += 1;
                if calls < 4 {
                    Err("busy")
                } else {
                    Ok(())
                }
            },
            |e| *e == "busy",
            |ms| slept += ms,
        );
        assert_eq!((r, calls, slept), (Ok(()), 4, 70), "succeeds after transient failures");

        let (mut calls, mut slept) = (0, 0);
        let r: Result<(), &str> = rename_retry(
            || {
                calls += 1;
                Err("busy")
            },
            |_| true,
            |ms| slept += ms,
        );
        assert_eq!((r, calls), (Err("busy"), RENAME_BACKOFF_MS.len() + 1), "gives up");
        assert!((900..=1500).contains(&slept), "total backoff {slept} ms, want about a second");

        let mut calls = 0;
        let r: Result<(), &str> = rename_retry(
            || {
                calls += 1;
                Err("busy")
            },
            |_| false,
            |_| panic!("slept"),
        );
        assert_eq!((r, calls), (Err("busy"), 1), "a permanent error is not retried");
    }

    /// TestRename_ReplacesOpenTarget: a rename over a file another handle
    /// holds open (released 50 ms later) succeeds.
    #[test]
    fn rename_replaces_open_target() {
        let dir = std::env::temp_dir().join(format!("rnav-fsx-open-{}", std::process::id()));
        mkdir_all_private(&dir).unwrap();
        let (src, dst) = (dir.join("src"), dir.join("dst"));
        fs::write(&src, b"new").unwrap();
        fs::write(&dst, b"old").unwrap();
        let f = fs::File::open(&dst).unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            drop(f);
        });
        rename(&src, &dst).unwrap();
        t.join().unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"new");
        let _ = fs::remove_dir_all(&dir);
    }
}
