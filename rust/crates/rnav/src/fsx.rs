//! The filesystem calls whose shape differs by OS, each doing what Go's os,
//! internal/atomic and codeindex/store do on that OS (rust/README.md,
//! "Platforms"):
//!
//! - permission bits (`0o600`, `0o700`, `0o644`) on Unix; ignored on Windows,
//!   as Go ignores them there;
//! - reading the index: a read-only mmap on Unix (store/mmap_unix.go); a
//!   plain read on Windows (store/mmap_windows.go), because a mapped section
//!   would make the writer's rename over the file fail;
//! - mtimes as Go's ModTime().UnixNano() (Windows: FILETIME, 100 ns);
//! - positional reads and writes (pread/pwrite; seek_read/seek_write);
//! - atomic.Rename: on Windows a rename over a file another process has open
//!   is retried with Go's backoff (rename_windows.go: errors 5, 32, 33).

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

/// atomic.Rename: os.Rename, retried on Windows while another process holds
/// the target (or source) open without FILE_SHARE_DELETE.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    const BACKOFF_MS: [u64; 7] = [10, 20, 40, 80, 150, 300, 400];
    let retryable = |e: &io::Error| cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33));
    let mut r = fs::rename(from, to);
    for ms in BACKOFF_MS {
        match &r {
            Err(e) if retryable(e) => {}
            _ => return r,
        }
        std::thread::sleep(std::time::Duration::from_millis(ms));
        r = fs::rename(from, to);
    }
    r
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
}
