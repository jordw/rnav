//! Path handling as Go's standard library does it, for both flavours:
//! `path/filepath` (Clean, Join, Rel, Dir, Base, IsAbs, VolumeName, ToSlash,
//! FromSlash, EvalSymlinks, Abs), `os.Getwd`, `os.UserHomeDir`, and rnav's
//! repo-relative path helpers (`rpath_*`; docs/port/README.md, "Platforms").
//!
//! The string algorithms take a [`Flavor`], so the Windows rules (drive
//! letters, UNC volumes, `\` and `/` both separators, case-insensitive
//! `Rel`) are unit-tested on every host against Go's own test tables. The
//! filesystem calls (`getwd`, `eval_symlinks`, `abs`) use [`OS`], the
//! flavour of the build target, exactly where Go's runtime.GOOS decides.
//!
//! Paths are `String`s holding the raw path bytes in `bstr`'s lossless encoding:
//! the raw bytes on Unix, WTF-8 on Windows (WTF-16 decoded as Go's syscall
//! package does, unpaired surrogates kept). The string algorithms only look
//! at ASCII, so they run on the encoded form; the filesystem calls decode
//! (`bstr::os`).

// from_slash, from_user, … take the flavour by value.
#![allow(clippy::wrong_self_convention)]

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flavor {
    pub windows: bool,
}

#[cfg_attr(not(test), allow(dead_code))]
pub const UNIX: Flavor = Flavor { windows: false };
#[cfg_attr(not(test), allow(dead_code))]
pub const WINDOWS: Flavor = Flavor { windows: true };
/// The build target's flavour (Go's runtime.GOOS == "windows").
pub const OS: Flavor = Flavor { windows: cfg!(windows) };

// Go's lazybuf: Clean's output is a prefix of its input until it first
// differs, and postClean looks at whether it ever differed.
struct LazyBuf<'a> {
    path: &'a [u8],
    buf: Option<Vec<u8>>,
    w: usize,
    vol_and_path: &'a [u8],
    vol_len: usize,
}

impl LazyBuf<'_> {
    fn index(&self, i: usize) -> u8 {
        match &self.buf {
            Some(b) => b[i],
            None => self.path[i],
        }
    }
    fn append(&mut self, c: u8) {
        if self.buf.is_none() {
            if self.w < self.path.len() && self.path[self.w] == c {
                self.w += 1;
                return;
            }
            let mut b = vec![0u8; self.path.len()];
            b[..self.w].copy_from_slice(&self.path[..self.w]);
            self.buf = Some(b);
        }
        let b = self.buf.as_mut().unwrap();
        if self.w < b.len() {
            b[self.w] = c;
        } else {
            b.push(c);
        }
        self.w += 1;
    }
    fn prepend(&mut self, prefix: &[u8]) {
        let b = self.buf.get_or_insert_with(Vec::new);
        b.splice(0..0, prefix.iter().copied());
        self.w += prefix.len();
    }
    fn string(&self) -> Vec<u8> {
        match &self.buf {
            None => self.vol_and_path[..self.vol_len + self.w].to_vec(),
            Some(b) => {
                let mut s = self.vol_and_path[..self.vol_len].to_vec();
                s.extend_from_slice(&b[..self.w]);
                s
            }
        }
    }
}

fn upper(c: u8) -> u8 {
    c.to_ascii_uppercase()
}

fn s(b: Vec<u8>) -> String {
    // Every cut and splice is at an ASCII byte, so UTF-8 in is UTF-8 out.
    String::from_utf8(b).expect("path ops keep UTF-8")
}

impl Flavor {
    pub fn separator(self) -> u8 {
        if self.windows {
            b'\\'
        } else {
            b'/'
        }
    }

    pub fn is_sep(self, c: u8) -> bool {
        c == b'/' || (self.windows && c == b'\\')
    }

    fn has_prefix_fold(self, p: &[u8], prefix: &[u8]) -> bool {
        if p.len() < prefix.len() {
            return false;
        }
        for i in 0..prefix.len() {
            if self.is_sep(prefix[i]) {
                if !self.is_sep(p[i]) {
                    return false;
                }
            } else if upper(prefix[i]) != upper(p[i]) {
                return false;
            }
        }
        !(p.len() > prefix.len() && !self.is_sep(p[prefix.len()]))
    }

    fn unc_len(self, p: &[u8], prefix_len: usize) -> usize {
        let mut count = 0;
        for (i, &c) in p.iter().enumerate().skip(prefix_len) {
            if self.is_sep(c) {
                count += 1;
                if count == 2 {
                    return i;
                }
            }
        }
        p.len()
    }

    /// filepathlite.volumeNameLen.
    pub fn volume_name_len(self, p: &str) -> usize {
        if !self.windows {
            return 0;
        }
        let p = p.as_bytes();
        if p.len() >= 2 && p[1] == b':' {
            return 2;
        }
        if p.is_empty() || !self.is_sep(p[0]) {
            return 0;
        }
        if self.has_prefix_fold(p, b"\\\\.\\UNC") {
            return self.unc_len(p, b"\\\\.\\UNC\\".len());
        }
        if self.has_prefix_fold(p, b"\\\\.") || self.has_prefix_fold(p, b"\\\\?") || self.has_prefix_fold(p, b"\\??") {
            if p.len() == 3 {
                return 3;
            }
            let rest = &p[4..];
            return match rest.iter().position(|&c| self.is_sep(c)) {
                None => p.len(),
                Some(i) => 4 + i,
            };
        }
        if p.len() >= 2 && self.is_sep(p[1]) {
            return self.unc_len(p, 2);
        }
        0
    }

    pub fn volume_name(self, p: &str) -> String {
        self.from_slash(&p[..self.volume_name_len(p)])
    }

    pub fn is_abs(self, p: &str) -> bool {
        if !self.windows {
            return p.starts_with('/');
        }
        let l = self.volume_name_len(p);
        if l == 0 {
            return false;
        }
        let b = p.as_bytes();
        if self.is_sep(b[0]) && self.is_sep(b[1]) {
            return true;
        }
        let rest = &b[l..];
        !rest.is_empty() && self.is_sep(rest[0])
    }

    pub fn to_slash(self, p: &str) -> String {
        if self.windows {
            p.replace('\\', "/")
        } else {
            p.to_string()
        }
    }

    pub fn from_slash(self, p: &str) -> String {
        if self.windows {
            p.replace('/', "\\")
        } else {
            p.to_string()
        }
    }

    /// filepath.Clean.
    pub fn clean(self, original: &str) -> String {
        let ob = original.as_bytes();
        let vol_len = self.volume_name_len(original);
        let path = &ob[vol_len..];
        if path.is_empty() {
            if vol_len > 1 && self.is_sep(ob[0]) && self.is_sep(ob[1]) {
                return self.from_slash(original);
            }
            return format!("{original}.");
        }
        let sep = self.separator();
        let rooted = self.is_sep(path[0]);
        let n = path.len();
        let mut out = LazyBuf { path, buf: None, w: 0, vol_and_path: ob, vol_len };
        let (mut r, mut dotdot) = (0, 0);
        if rooted {
            out.append(sep);
            r = 1;
            dotdot = 1;
        }
        while r < n {
            if self.is_sep(path[r]) || (path[r] == b'.' && (r + 1 == n || self.is_sep(path[r + 1]))) {
                // empty or `.` element
                r += 1;
            } else if path[r] == b'.' && path[r + 1] == b'.' && (r + 2 == n || self.is_sep(path[r + 2])) {
                r += 2;
                if out.w > dotdot {
                    out.w -= 1;
                    while out.w > dotdot && !self.is_sep(out.index(out.w)) {
                        out.w -= 1;
                    }
                } else if !rooted {
                    if out.w > 0 {
                        out.append(sep);
                    }
                    out.append(b'.');
                    out.append(b'.');
                    dotdot = out.w;
                }
            } else {
                if (rooted && out.w != 1) || (!rooted && out.w != 0) {
                    out.append(sep);
                }
                while r < n && !self.is_sep(path[r]) {
                    out.append(path[r]);
                    r += 1;
                }
            }
        }
        if out.w == 0 {
            out.append(b'.');
        }
        if self.windows {
            self.post_clean(&mut out);
        }
        self.from_slash(&s(out.string()))
    }

    fn post_clean(self, out: &mut LazyBuf) {
        if out.vol_len != 0 || out.buf.is_none() {
            return;
        }
        let b = out.buf.as_ref().unwrap()[..out.w].to_vec();
        for &c in &b {
            if self.is_sep(c) {
                break;
            }
            if c == b':' {
                out.prepend(&[b'.', self.separator()]);
                return;
            }
        }
        if b.len() >= 3 && self.is_sep(b[0]) && b[1] == b'?' && b[2] == b'?' {
            out.prepend(&[self.separator(), b'.']);
        }
    }

    /// filepath.Join.
    pub fn join(self, elems: &[&str]) -> String {
        if !self.windows {
            return match elems.iter().position(|e| !e.is_empty()) {
                Some(i) => self.clean(&elems[i..].join("/")),
                None => String::new(),
            };
        }
        let mut b: Vec<u8> = Vec::new();
        let mut last: u8 = 0;
        for e in elems {
            let mut e = e.as_bytes();
            if b.is_empty() {
            } else if self.is_sep(last) {
                while !e.is_empty() && self.is_sep(e[0]) {
                    e = &e[1..];
                }
                if b.len() == 1 && e.starts_with(b"??") && (e.len() == 2 || self.is_sep(e[2])) {
                    b.extend_from_slice(b".\\");
                }
            } else if last == b':' {
            } else {
                b.push(b'\\');
                last = b'\\';
            }
            if !e.is_empty() {
                b.extend_from_slice(e);
                last = e[e.len() - 1];
            }
        }
        if b.is_empty() {
            return String::new();
        }
        self.clean(&s(b))
    }

    fn same_word(self, a: &str, b: &str) -> bool {
        if self.windows {
            equal_fold(a, b)
        } else {
            a == b
        }
    }

    /// filepath.Rel; None where Go returns an error.
    pub fn rel(self, basepath: &str, targpath: &str) -> Option<String> {
        let base_vol = self.volume_name(basepath);
        let targ_vol = self.volume_name(targpath);
        let base_c = self.clean(basepath);
        let targ_c = self.clean(targpath);
        if self.same_word(&targ_c, &base_c) {
            return Some(".".into());
        }
        let sep = self.separator();
        let mut base = &base_c[base_vol.len()..];
        let targ = &targ_c[targ_vol.len()..];
        let sep_s = if self.windows { "\\" } else { "/" };
        if base == "." {
            base = "";
        } else if base.is_empty() && self.volume_name_len(&base_vol) > 2 {
            base = sep_s;
        }
        let base_slashed = base.as_bytes().first() == Some(&sep);
        let targ_slashed = targ.as_bytes().first() == Some(&sep);
        if base_slashed != targ_slashed || !self.same_word(&base_vol, &targ_vol) {
            return None;
        }
        let (bb, tb) = (base.as_bytes(), targ.as_bytes());
        let (bl, tl) = (bb.len(), tb.len());
        let (mut b0, mut bi, mut t0, mut ti) = (0, 0, 0, 0);
        loop {
            while bi < bl && bb[bi] != sep {
                bi += 1;
            }
            while ti < tl && tb[ti] != sep {
                ti += 1;
            }
            if !self.same_word(&targ[t0..ti], &base[b0..bi]) {
                break;
            }
            if bi < bl {
                bi += 1;
            }
            if ti < tl {
                ti += 1;
            }
            b0 = bi;
            t0 = ti;
        }
        if &base[b0..bi] == ".." {
            return None;
        }
        if b0 != bl {
            let seps = bb[b0..bl].iter().filter(|&&c| c == sep).count();
            let mut buf = String::from("..");
            for _ in 0..seps {
                buf.push_str(sep_s);
                buf.push_str("..");
            }
            if t0 != tl {
                buf.push_str(sep_s);
                buf.push_str(&targ[t0..]);
            }
            return Some(buf);
        }
        Some(targ[t0..].to_string())
    }

    /// filepath.Dir.
    pub fn dir(self, p: &str) -> String {
        let vol = self.volume_name(p);
        let vl = self.volume_name_len(p);
        let b = p.as_bytes();
        let mut i = b.len() as isize - 1;
        while i >= vl as isize && !self.is_sep(b[i as usize]) {
            i -= 1;
        }
        let dir = self.clean(&p[vl..(i + 1) as usize]);
        if dir == "." && vl > 2 {
            return vol;
        }
        vol + &dir
    }

    /// filepath.Base.
    pub fn base(self, p: &str) -> String {
        if p.is_empty() {
            return ".".into();
        }
        let mut p = p;
        while !p.is_empty() && self.is_sep(*p.as_bytes().last().unwrap()) {
            p = &p[..p.len() - 1];
        }
        p = &p[self.volume_name_len(p)..];
        if let Some(i) = p.bytes().rposition(|c| self.is_sep(c)) {
            p = &p[i + 1..];
        }
        if p.is_empty() {
            return (self.separator() as char).to_string();
        }
        p.to_string()
    }

    /// A path as the user typed it, slash form: on Windows `a\b` and `a/b`
    /// are the same path.
    pub fn from_user(self, p: &str) -> String {
        if self.windows {
            p.replace('\\', "/")
        } else {
            p.to_string()
        }
    }

    /// filepath.Rel in slash form.
    pub fn rpath_rel(self, root: &str, target: &str) -> Option<String> {
        self.rel(root, target).map(|r| self.to_slash(&r))
    }

    /// A repo-relative slash path joined onto root, OS form.
    pub fn rpath_abs(self, root: &str, rel: &str) -> String {
        self.join(&[root, &self.from_slash(rel)])
    }

    /// The Windows half of EvalSymlinks: toNorm with a normBase that returns
    /// the on-disk spelling of a path's last element.
    #[cfg_attr(not(any(test, windows)), allow(dead_code))]
    pub fn to_norm(self, path: &str, norm_base: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        if path.is_empty() {
            return Some(String::new());
        }
        let vol = {
            let v = self.volume_name(path);
            if v.len() > 2 {
                v
            } else {
                v.to_uppercase()
            }
        };
        let mut p = &path[vol.len()..];
        if p.is_empty() || p == "." || p == "\\" {
            return Some(vol + p);
        }
        let mut norm = String::new();
        loop {
            let last = p.rfind('\\');
            if p[last.map_or(0, |i| i + 1)..] == *".." {
                norm = format!("{p}\\{norm}");
                break;
            }
            let name = norm_base(&format!("{vol}{p}"))?;
            norm = format!("{name}\\{norm}");
            match last {
                None => break,
                Some(0) => {
                    norm = format!("\\{norm}");
                    break;
                }
                Some(i) => p = &p[..i],
            }
        }
        norm.pop();
        Some(vol + &norm)
    }
}

/// Orders two repo-relative slash paths as Go orders the absolute OS paths
/// they stand for (one root prefix, then the OS form: `\` on Windows).
pub fn os_path_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    if !OS.windows {
        return crate::bstr::cmp(a, b);
    }
    let m = |c: &u8| if *c == b'/' { b'\\' } else { *c };
    crate::bstr::dec(a).iter().map(m).cmp(crate::bstr::dec(b).iter().map(m))
}

/// strings.EqualFold for paths. Go folds by Unicode simple case folding; this
/// compares rune by rune through the one-to-one lower and upper mappings,
/// which give the same pairs (the Kelvin sign and long s included) for every
/// letter with a single-rune case mapping. Runes as Go decodes them
/// (`bstr::go_chars`): two invalid bytes are both U+FFFD, so equal, as in Go.
pub fn equal_fold(a: &str, b: &str) -> bool {
    let mut ia = crate::bstr::go_chars(a);
    let mut ib = crate::bstr::go_chars(b);
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) => {
                if x == y {
                    continue;
                }
                let lo = |c: char| {
                    let mut l = c.to_lowercase();
                    match (l.next(), l.next()) {
                        (Some(c), None) => c,
                        _ => c,
                    }
                };
                let up = |c: char| {
                    let mut u = c.to_uppercase();
                    match (u.next(), u.next()) {
                        (Some(c), None) => c,
                        _ => c,
                    }
                };
                if lo(x) == lo(y) || up(x) == up(y) {
                    continue;
                }
                return false;
            }
            _ => return false,
        }
    }
}

// ------------------------------------------------------------ filesystem

/// A path as Go sees it, `bstr`-encoded: the raw bytes on Unix, WTF-8 on
/// Windows (as Go decodes WTF-16).
pub fn path_string(p: &Path) -> String {
    crate::bstr::from_path(p)
}

/// os.Getwd: on Unix $PWD when it is absolute and names the same directory
/// as "."; else the OS's current directory (GetCurrentDirectory on Windows,
/// which never looks at $PWD).
pub fn getwd() -> std::io::Result<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Some(pwd) = std::env::var_os("PWD") {
            let p = PathBuf::from(&pwd);
            if p.is_absolute() {
                let dot = std::fs::metadata(".")?;
                if let Ok(m) = std::fs::metadata(&p) {
                    if m.dev() == dot.dev() && m.ino() == dot.ino() {
                        return Ok(p);
                    }
                }
            }
        }
    }
    std::env::current_dir()
}

/// os.UserHomeDir: $HOME, or %USERPROFILE% on Windows; None when unset or
/// empty.
pub fn user_home_dir() -> Option<String> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).filter(|v| !v.is_empty()).map(|v| path_string(Path::new(&v)))
}

/// filepath.Abs: Clean(Join(Getwd(), p)) on Unix; on Windows
/// Clean(GetFullPathName(p)) (Rust's `path::absolute` is that call).
pub fn abs(p: &str) -> Option<String> {
    if OS.windows {
        let p = if p.is_empty() { "." } else { p };
        let full = std::path::absolute(crate::bstr::os(p)).ok()?;
        return Some(OS.clean(&path_string(&full)));
    }
    if OS.is_abs(p) {
        return Some(OS.clean(p));
    }
    let wd = getwd().ok()?;
    Some(OS.join(&[&path_string(&wd), p]))
}

/// What Go's os.Lstat says about one path, in the terms walkSymlinks uses.
#[derive(Debug, PartialEq, Eq)]
pub enum LKind {
    Symlink,
    Dir,
    Other,
}

/// os.Lstat as Go types it. On Windows only IO_REPARSE_TAG_SYMLINK is a
/// symlink; a junction (mount point) is neither a symlink nor a directory
/// (Go 1.23's rule, os/types_windows.go).
pub fn lstat_kind(p: &str) -> std::io::Result<LKind> {
    let md = std::fs::symlink_metadata(crate::bstr::os(p))?;
    let ft = md.file_type();
    #[cfg(windows)]
    if ft.is_symlink() {
        return Ok(if win::reparse_tag(&crate::bstr::os(p)) == Some(win::IO_REPARSE_TAG_SYMLINK) {
            LKind::Symlink
        } else {
            LKind::Other
        });
    }
    if ft.is_symlink() {
        Ok(LKind::Symlink)
    } else if ft.is_dir() {
        Ok(LKind::Dir)
    } else {
        Ok(LKind::Other)
    }
}

/// os.Readlink. Windows: Go turns `\??\C:\x` into `C:\x` and `\??\UNC\h\s`
/// into `\\h\s`; Rust's read_link gives those as `\\?\C:\x` / `\\?\UNC\…`.
pub fn readlink(p: &str) -> std::io::Result<String> {
    let t = path_string(&std::fs::read_link(crate::bstr::os(p))?);
    if OS.windows {
        if let Some(rest) = t.strip_prefix("\\\\?\\") {
            let r = rest.as_bytes();
            if r.len() >= 2 && r[1] == b':' {
                return Ok(rest.to_string());
            }
            if let Some(unc) = rest.strip_prefix("UNC\\") {
                return Ok(format!("\\\\{unc}"));
            }
        }
    }
    Ok(t)
}

/// filepath.walkSymlinks for the build target, over the injected lstat and
/// readlink (tests drive it with a fake filesystem).
pub fn walk_symlinks(
    f: Flavor,
    path: &str,
    lstat: &dyn Fn(&str) -> std::io::Result<LKind>,
    readlink: &dyn Fn(&str) -> std::io::Result<String>,
) -> std::io::Result<String> {
    let mut path = path.to_string();
    let sep = if f.windows { "\\" } else { "/" };
    let mut vol_len = f.volume_name_len(&path);
    if vol_len < path.len() && f.is_sep(path.as_bytes()[vol_len]) {
        vol_len += 1;
    }
    let mut vol = path[..vol_len].to_string();
    let mut dest = vol.clone();
    let mut links = 0;
    let mut start = vol_len;
    let mut end;
    let last_sep = |d: &str, vol_len: usize| -> Option<usize> {
        let b = d.as_bytes();
        (vol_len..b.len()).rev().find(|&r| f.is_sep(b[r]))
    };
    while start < path.len() {
        let b = path.as_bytes();
        while start < b.len() && f.is_sep(b[start]) {
            start += 1;
        }
        end = start;
        while end < b.len() && !f.is_sep(b[end]) {
            end += 1;
        }
        let is_windows_dot = f.windows && &path[f.volume_name_len(&path)..] == ".";
        if end == start {
            break;
        } else if &path[start..end] == "." && !is_windows_dot {
            start = end;
            continue;
        } else if &path[start..end] == ".." {
            match last_sep(&dest, vol_len) {
                Some(r) if &dest[r + 1..] != ".." => dest.truncate(r),
                _ => {
                    if dest.len() > vol_len {
                        dest.push_str(sep);
                    }
                    dest.push_str("..");
                }
            }
            start = end;
            continue;
        }
        if dest.len() > f.volume_name_len(&dest) && !f.is_sep(*dest.as_bytes().last().unwrap()) {
            dest.push_str(sep);
        }
        dest.push_str(&path[start..end]);
        let kind = lstat(&dest)?;
        if kind != LKind::Symlink {
            if kind != LKind::Dir && end < path.len() {
                return Err(std::io::Error::other("not a directory"));
            }
            start = end;
            continue;
        }
        links += 1;
        if links > 255 {
            return Err(std::io::Error::other("EvalSymlinks: too many links"));
        }
        let link = readlink(&dest)?;
        if is_windows_dot && !f.is_abs(&link) {
            break;
        }
        path = format!("{}{}", link, &path[end..]);
        let v = f.volume_name_len(&link);
        let lb = link.as_bytes();
        if v > 0 {
            let mut v = v;
            if v < lb.len() && f.is_sep(lb[v]) {
                v += 1;
            }
            vol = link[..v].to_string();
            dest = vol.clone();
            end = vol.len();
        } else if !lb.is_empty() && f.is_sep(lb[0]) {
            dest = link[..1].to_string();
            end = 1;
            vol = link[..1].to_string();
            vol_len = 1;
        } else {
            match last_sep(&dest, vol_len) {
                None => dest = vol.clone(),
                Some(r) => dest.truncate(r),
            }
            end = 0;
        }
        start = end;
    }
    let _ = &vol;
    Ok(f.clean(&dest))
}

/// filepath.EvalSymlinks on the build target. Unlike `fs::canonicalize` it
/// keeps the spelling it was given (macOS: no case correction; Windows: no
/// `\\?\` prefix) and, on Windows, normalizes each element's case through
/// FindFirstFile as Go's toNorm does.
pub fn eval_symlinks(path: &str) -> Option<String> {
    let p = walk_symlinks(OS, path, &lstat_kind, &readlink).ok()?;
    #[cfg(windows)]
    {
        return OS.to_norm(&p, &win::norm_base);
    }
    #[allow(unreachable_code)]
    Some(p)
}

#[cfg(windows)]
pub mod win {
    //! The kernel32 calls Go's os and path/filepath make on Windows that
    //! std does not expose (Go itself calls kernel32 directly).
    use std::os::windows::ffi::OsStrExt;

    pub const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
    pub const IO_REPARSE_TAG_DEDUP: u32 = 0x8000_0013;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[repr(C)]
    struct FileTime {
        lo: u32,
        hi: u32,
    }

    #[repr(C)]
    struct Win32FindDataW {
        attributes: u32,
        creation: FileTime,
        access: FileTime,
        write: FileTime,
        size_high: u32,
        size_low: u32,
        reserved0: u32,
        reserved1: u32,
        file_name: [u16; 260],
        alternate: [u16; 14],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn FindFirstFileW(name: *const u16, data: *mut Win32FindDataW) -> isize;
        fn FindClose(h: isize) -> i32;
        fn FormatMessageW(
            flags: u32,
            source: *const core::ffi::c_void,
            id: u32,
            lang: u32,
            buf: *mut u16,
            size: u32,
            args: *const core::ffi::c_void,
        ) -> u32;
    }

    fn find_first(p: &std::path::Path) -> Option<Win32FindDataW> {
        let mut w: Vec<u16> = p.as_os_str().encode_wide().collect();
        if w.contains(&0) {
            return None;
        }
        w.push(0);
        // SAFETY: w is NUL-terminated; data is a plain C struct.
        unsafe {
            let mut data: Win32FindDataW = std::mem::zeroed();
            let h = FindFirstFileW(w.as_ptr(), &mut data);
            if h == INVALID_HANDLE_VALUE {
                return None;
            }
            FindClose(h);
            Some(data)
        }
    }

    /// path/filepath.normBase: the on-disk spelling of p's last element.
    pub fn norm_base(p: &str) -> Option<String> {
        let d = find_first(&crate::bstr::os(p))?;
        let n = d.file_name.iter().position(|&c| c == 0).unwrap_or(d.file_name.len());
        Some(crate::bstr::enc(&crate::bstr::decode_wtf16(&d.file_name[..n])))
    }

    /// The reparse tag of p (FindFirstFile's dwReserved0, as Go's ReadDir
    /// reads it), None when p is not a reparse point.
    pub fn reparse_tag(p: &std::path::Path) -> Option<u32> {
        let d = find_first(p)?;
        (d.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0).then_some(d.reserved0)
    }

    /// Whether Go's os.Lstat calls p a regular file: no reparse point, or a
    /// DEDUP one (anything else is ModeIrregular or a link).
    pub fn go_regular(p: &std::path::Path, md: &std::fs::Metadata) -> bool {
        use std::os::windows::fs::MetadataExt;
        if !md.file_type().is_file() && !md.file_type().is_symlink() {
            return false;
        }
        if md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
            return true;
        }
        reparse_tag(p) == Some(IO_REPARSE_TAG_DEDUP)
    }

    /// Whether Go's ReadDir types this entry a symlink (IO_REPARSE_TAG_SYMLINK
    /// only; a junction is ModeIrregular, walked as a file).
    pub fn go_symlink(p: &std::path::Path) -> bool {
        reparse_tag(p) == Some(IO_REPARSE_TAG_SYMLINK)
    }

    /// syscall.Errno.Error: FormatMessage in US English, trailing CR/LF
    /// trimmed.
    pub fn errno_text(code: u32) -> String {
        const FLAGS: u32 = 0x1000 | 0x2000 | 0x200; // FROM_SYSTEM | ARGUMENT_ARRAY | IGNORE_INSERTS
        let mut b = [0u16; 300];
        // SAFETY: b is a writable buffer of the given length.
        let mut n =
            unsafe { FormatMessageW(FLAGS, std::ptr::null(), code, 0x0409, b.as_mut_ptr(), 300, std::ptr::null()) };
        if n == 0 {
            n = unsafe { FormatMessageW(FLAGS, std::ptr::null(), code, 0, b.as_mut_ptr(), 300, std::ptr::null()) };
            if n == 0 {
                return format!("winapi error #{code}");
            }
        }
        let mut n = n as usize;
        while n > 0 && (b[n - 1] == b'\n' as u16 || b[n - 1] == b'\r' as u16) {
            n -= 1;
        }
        String::from_utf16_lossy(&b[..n])
    }
}

/// syscall.ENOTDIR's text, as os.MkdirAll returns it for a path that is a
/// file: "not a directory" on Unix; on Windows Go defines ENOTDIR as
/// ERROR_PATH_NOT_FOUND, so it is that error's system text ("The system
/// cannot find the path specified.").
pub fn enotdir_text() -> String {
    #[cfg(windows)]
    return win::errno_text(3);
    #[cfg(not(windows))]
    return "not a directory".into();
}

/// An io::Error as Go's syscall error text: Windows' own message text
/// there (FormatMessage); on Unix the C library's strerror with its first
/// letter lowered, which is Go's table ("no such file or directory",
/// "operation not permitted", "is a directory", …) for the errors a path
/// or a read meets.
pub fn errno_text(e: &std::io::Error) -> String {
    #[cfg(windows)]
    if let Some(code) = e.raw_os_error() {
        return win::errno_text(code as u32);
    }
    if e.raw_os_error().is_none() {
        return match e.kind() {
            std::io::ErrorKind::NotFound => "no such file or directory".into(),
            std::io::ErrorKind::PermissionDenied => "permission denied".into(),
            _ => e.to_string(),
        };
    }
    let s = e.to_string();
    let mut t = match s.find(" (os error") {
        Some(i) => s[..i].to_string(),
        None => s,
    };
    if let Some(c) = t.get(..1) {
        let l = c.to_ascii_lowercase();
        t.replace_range(..1, &l);
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    // Go 1.24 src/path/filepath/path_test.go: cleantests (both flavours),
    // wincleantests, jointests, winjointests, reltests, winreltests,
    // dirtests, windirtests, basetests, winbasetests, winisabstests.

    const CLEAN: &[(&str, &str)] = &[
        ("abc", "abc"),
        ("abc/def", "abc/def"),
        ("a/b/c", "a/b/c"),
        (".", "."),
        ("..", ".."),
        ("../..", "../.."),
        ("../../abc", "../../abc"),
        ("/abc", "/abc"),
        ("/", "/"),
        ("", "."),
        ("abc/", "abc"),
        ("abc/def/", "abc/def"),
        ("a/b/c/", "a/b/c"),
        ("./", "."),
        ("../", ".."),
        ("../../", "../.."),
        ("/abc/", "/abc"),
        ("abc//def//ghi", "abc/def/ghi"),
        ("//abc", "/abc"),
        ("///abc", "/abc"),
        ("//abc//", "/abc"),
        ("abc//", "abc"),
        ("abc/./def", "abc/def"),
        ("/./abc/def", "/abc/def"),
        ("abc/.", "abc"),
        ("abc/def/ghi/../jkl", "abc/def/jkl"),
        ("abc/def/../ghi/../jkl", "abc/jkl"),
        ("abc/def/..", "abc"),
        ("abc/def/../..", "."),
        ("/abc/def/../..", "/"),
        ("abc/def/../../..", ".."),
        ("/abc/def/../../..", "/"),
        ("abc/def/../../../ghi/jkl/../../../mno", "../../mno"),
        ("/../abc", "/abc"),
        ("a/../b:/../../c", "../c"),
        ("abc/./../def", "def"),
        ("abc//./../def", "def"),
        ("abc/../../././../def", "../../def"),
    ];

    const WIN_CLEAN: &[(&str, &str)] = &[
        ("c:", "c:."),
        ("c:\\", "c:\\"),
        ("c:\\abc", "c:\\abc"),
        ("c:abc\\..\\..\\.\\.\\..\\def", "c:..\\..\\def"),
        ("c:\\abc\\def\\..\\..", "c:\\"),
        ("c:\\..\\abc", "c:\\abc"),
        ("c:..\\abc", "c:..\\abc"),
        ("c:\\b:\\..\\..\\..\\d", "c:\\d"),
        ("\\", "\\"),
        ("/", "\\"),
        ("\\\\i\\..\\c$", "\\\\i\\..\\c$"),
        ("\\\\i\\..\\i\\c$", "\\\\i\\..\\i\\c$"),
        ("\\\\i\\..\\I\\c$", "\\\\i\\..\\I\\c$"),
        ("\\\\host\\share\\foo\\..\\bar", "\\\\host\\share\\bar"),
        ("//host/share/foo/../baz", "\\\\host\\share\\baz"),
        ("\\\\host\\share\\foo\\..\\..\\..\\..\\bar", "\\\\host\\share\\bar"),
        ("\\\\.\\C:\\a\\..\\..\\..\\..\\bar", "\\\\.\\C:\\bar"),
        ("\\\\.\\C:\\\\\\\\a", "\\\\.\\C:\\a"),
        ("\\\\a\\b\\..\\c", "\\\\a\\b\\c"),
        ("\\\\a\\b", "\\\\a\\b"),
        (".\\c:", ".\\c:"),
        (".\\c:\\foo", ".\\c:\\foo"),
        (".\\c:foo", ".\\c:foo"),
        ("//abc", "\\\\abc"),
        ("///abc", "\\\\\\abc"),
        ("//abc//", "\\\\abc\\\\"),
        ("\\\\?\\C:\\", "\\\\?\\C:\\"),
        ("\\\\?\\C:\\a", "\\\\?\\C:\\a"),
        ("a/../c:", ".\\c:"),
        ("a\\..\\c:", ".\\c:"),
        ("a/../c:/a", ".\\c:\\a"),
        ("a/../../c:", "..\\c:"),
        ("foo:bar", "foo:bar"),
        ("/a/../??/a", "\\.\\??\\a"),
    ];

    fn slash_to_win(s: &str) -> String {
        s.replace('/', "\\")
    }

    #[test]
    fn clean_matches_go() {
        for (i, o) in CLEAN {
            assert_eq!(UNIX.clean(i), *o, "unix Clean({i:?})");
        }
        for (i, o) in WIN_CLEAN {
            assert_eq!(WINDOWS.clean(i), *o, "windows Clean({i:?})");
        }
        // Go's own leading-slash, non-windows-only cases.
        assert_eq!(UNIX.clean("abc:d//x/.."), "abc:d");
        assert_eq!(WINDOWS.clean("abc:d//x/.."), ".\\abc:d");
        assert_eq!(WINDOWS.clean("abc:d"), "abc:d");
    }

    #[test]
    fn join_matches_go() {
        let unix: &[(&[&str], &str)] = &[
            (&["a", "b"], "a/b"),
            (&["a", ""], "a"),
            (&["", "b"], "b"),
            (&["/", "a"], "/a"),
            (&["/", "a/b"], "/a/b"),
            (&["/", ""], "/"),
            (&["/a", "b"], "/a/b"),
            (&["a", "/b"], "a/b"),
            (&["/a", "/b"], "/a/b"),
            (&["a/", "b"], "a/b"),
            (&["a/", ""], "a"),
            (&["", ""], ""),
            (&["/", "a", "b"], "/a/b"),
        ];
        for (e, o) in unix {
            assert_eq!(UNIX.join(e), *o, "unix Join({e:?})");
        }
        let win: &[(&[&str], &str)] = &[
            (&["directory", "file"], "directory\\file"),
            (&["C:\\Windows\\", "System32"], "C:\\Windows\\System32"),
            (&["C:\\Windows\\", ""], "C:\\Windows"),
            (&["C:\\", "Windows"], "C:\\Windows"),
            (&["C:", "a"], "C:a"),
            (&["C:", "a\\b"], "C:a\\b"),
            (&["C:", "a", "b"], "C:a\\b"),
            (&["C:", "", "b"], "C:b"),
            (&["C:", "", "", "b"], "C:b"),
            (&["C:", ""], "C:."),
            (&["C:", "", ""], "C:."),
            (&["C:", "\\a"], "C:\\a"),
            (&["C:", "", "\\a"], "C:\\a"),
            (&["C:.", "a"], "C:a"),
            (&["C:a", "b"], "C:a\\b"),
            (&["C:a", "b", "d"], "C:a\\b\\d"),
            (&["\\\\host\\share", "foo"], "\\\\host\\share\\foo"),
            (&["\\\\host\\share\\foo"], "\\\\host\\share\\foo"),
            (&["//host/share", "foo/bar"], "\\\\host\\share\\foo\\bar"),
            (&["\\"], "\\"),
            (&["\\", ""], "\\"),
            (&["\\", "a"], "\\a"),
            (&["\\\\", "a"], "\\\\a"),
            (&["\\", "a", "b"], "\\a\\b"),
            (&["\\\\", "a", "b"], "\\\\a\\b"),
            (&["\\", "\\\\a\\b", "c"], "\\a\\b\\c"),
            (&["\\\\a", "b", "c"], "\\\\a\\b\\c"),
            (&["\\\\a\\", "b", "c"], "\\\\a\\b\\c"),
            (&["//", "a"], "\\\\a"),
            (&["a:\\b\\c", "x\\..\\y:\\..\\..\\z"], "a:\\b\\z"),
            (&["\\", "??\\a"], "\\.\\??\\a"),
        ];
        for (e, o) in win {
            assert_eq!(WINDOWS.join(e), *o, "windows Join({e:?})");
        }
    }

    #[test]
    fn rel_matches_go() {
        let rel: &[(&str, &str, Option<&str>)] = &[
            ("a/b", "a/b", Some(".")),
            ("a/b/.", "a/b", Some(".")),
            ("a/b", "a/b/.", Some(".")),
            ("./a/b", "a/b", Some(".")),
            ("a/b", "./a/b", Some(".")),
            ("ab/cd", "ab/cde", Some("../cde")),
            ("ab/cd", "ab/c", Some("../c")),
            ("a/b", "a/b/c/d", Some("c/d")),
            ("a/b", "a/b/../c", Some("../c")),
            ("a/b/../c", "a/b", Some("../b")),
            ("a/b/c", "a/c/d", Some("../../c/d")),
            ("a/b", "c/d", Some("../../c/d")),
            ("a/b/c/d", "a/b", Some("../..")),
            ("a/b/c/d", "a/b/", Some("../..")),
            ("a/b/c/d/", "a/b", Some("../..")),
            ("a/b/c/d/", "a/b/", Some("../..")),
            ("../../a/b", "../../a/b/c/d", Some("c/d")),
            ("/a/b", "/a/b", Some(".")),
            ("/a/b/.", "/a/b", Some(".")),
            ("/a/b", "/a/b/.", Some(".")),
            ("/ab/cd", "/ab/cde", Some("../cde")),
            ("/ab/cd", "/ab/c", Some("../c")),
            ("/a/b", "/a/b/c/d", Some("c/d")),
            ("/a/b", "/a/b/../c", Some("../c")),
            ("/a/b/../c", "/a/b", Some("../b")),
            ("/a/b/c", "/a/c/d", Some("../../c/d")),
            ("/a/b", "/c/d", Some("../../c/d")),
            ("/a/b/c/d", "/a/b", Some("../..")),
            ("/a/b/c/d", "/a/b/", Some("../..")),
            ("/a/b/c/d/", "/a/b", Some("../..")),
            ("/a/b/c/d/", "/a/b/", Some("../..")),
            ("/../../a/b", "/../../a/b/c/d", Some("c/d")),
            (".", "a/b", Some("a/b")),
            (".", "..", Some("..")),
            ("..", ".", None),
            ("..", "a", None),
            ("../..", "..", None),
            ("a", "/a", None),
            ("/a", "a", None),
        ];
        for (b, t, o) in rel {
            assert_eq!(UNIX.rel(b, t).as_deref(), *o, "unix Rel({b:?}, {t:?})");
            let w = o.map(slash_to_win);
            assert_eq!(WINDOWS.rel(b, t), w, "windows Rel({b:?}, {t:?})");
        }
        let win: &[(&str, &str, Option<&str>)] = &[
            ("C:a\\b\\c", "C:a/b/d", Some("..\\d")),
            ("C:\\", "D:\\", None),
            ("C:", "D:", None),
            ("C:\\Projects", "c:\\projects\\src", Some("src")),
            ("C:\\Projects", "c:\\projects", Some(".")),
            ("C:\\Projects\\a\\..", "c:\\projects", Some(".")),
            ("\\\\host\\share", "\\\\host\\share\\file.txt", Some("file.txt")),
        ];
        for (b, t, o) in win {
            assert_eq!(WINDOWS.rel(b, t).as_deref(), *o, "windows Rel({b:?}, {t:?})");
        }
    }

    #[test]
    fn dir_base_abs_match_go() {
        for (i, o) in [("", "."), (".", "."), ("/.", "/"), ("/", "/"), ("/foo", "/"), ("x/", "x"), ("abc", ".")] {
            assert_eq!(UNIX.dir(i), o, "unix Dir({i:?})");
        }
        for (i, o) in [
            ("c:\\", "c:\\"),
            ("c:.", "c:."),
            ("c:\\a\\b", "c:\\a"),
            ("c:a\\b", "c:a"),
            ("c:a\\b\\c", "c:a\\b"),
            ("\\\\host\\share", "\\\\host\\share"),
            ("\\\\host\\share\\", "\\\\host\\share\\"),
            ("\\\\host\\share\\a", "\\\\host\\share\\"),
            ("\\\\host\\share\\a\\b", "\\\\host\\share\\a"),
            ("\\\\\\\\", "\\\\\\\\"),
        ] {
            assert_eq!(WINDOWS.dir(i), o, "windows Dir({i:?})");
        }
        for (i, o) in [("", "."), (".", "."), ("/.", "."), ("/", "/"), ("////", "/"), ("x/", "x"), ("abc", "abc")] {
            assert_eq!(UNIX.base(i), o, "unix Base({i:?})");
        }
        for (i, o) in [
            ("c:", "\\"),
            ("c:.", "."),
            ("c:\\a\\b", "b"),
            ("c:a\\b", "b"),
            ("c:a\\b\\c", "c"),
            ("\\\\host\\share\\", "\\"),
            ("\\\\host\\share\\a", "a"),
            ("\\\\host\\share\\a\\b", "b"),
        ] {
            assert_eq!(WINDOWS.base(i), o, "windows Base({i:?})");
        }
        for (i, o) in [
            ("C:\\", true),
            ("c\\", false),
            ("c::", false),
            ("c:", false),
            ("/", false),
            ("\\", false),
            ("\\Windows", false),
            ("c:a\\b", false),
            ("c:\\a\\b", true),
            ("c:/a/b", true),
            ("\\\\host\\share", true),
            ("\\\\host\\share\\", true),
            ("\\\\host\\share\\foo", true),
            ("//host/share/foo/bar", true),
            ("\\\\?\\a\\b\\c", true),
            ("\\??\\a\\b\\c", true),
        ] {
            assert_eq!(WINDOWS.is_abs(i), o, "windows IsAbs({i:?})");
        }
    }

    /// Every case of testdata/winpath.in against the goldens recorded from
    /// Go's own Windows path/filepath code: Clean, Join, Rel, Dir, Base,
    /// IsAbs, VolumeName and toNorm (normBase stubbed to upper-case the last
    /// element, as Go's TestToNorm does).
    #[test]
    fn windows_flavor_matches_go_winpathdump() {
        let golden = include_str!("../testdata/winpath.golden");
        let nb = |p: &str| -> Option<String> { Some(p[p.rfind('\\').map_or(0, |i| i + 1)..].to_uppercase()) };
        let mut n = 0;
        let mut bad = Vec::new();
        for line in golden.lines() {
            let (input, want) = line.rsplit_once(" => ").unwrap();
            let mut f: Vec<&str> = input.split(" | ").collect();
            let parts = f.len();
            f.extend(["", ""]);
            let got = match f[0] {
                "clean" => WINDOWS.clean(f[1]),
                "join" => WINDOWS.join(&f[1..parts]),
                "rel" if want == "!hang" => continue, // a Go bug (SPIKE-step2-platforms.md)
                "rel" => WINDOWS.rel(f[1], f[2]).unwrap_or("!err".into()),
                "dir" => WINDOWS.dir(f[1]),
                "base" => WINDOWS.base(f[1]),
                "isabs" => WINDOWS.is_abs(f[1]).to_string(),
                "vol" => WINDOWS.volume_name(f[1]),
                "tonorm" => WINDOWS.to_norm(f[1], &nb).unwrap_or("!err".into()),
                op => panic!("unknown op {op}"),
            };
            n += 1;
            if got != want {
                bad.push(format!("{input} => go {want:?}, rust {got:?}"));
            }
        }
        assert!(n > 10_000, "corpus too small: {n}");
        assert!(bad.is_empty(), "{} of {n} differ:\n{}", bad.len(), bad[..bad.len().min(30)].join("\n"));
    }

    /// The same corpus against the real path/filepath of a Unix host
    /// (the unixpath goldens).
    #[test]
    fn unix_flavor_matches_go_filepath() {
        let golden = include_str!("../testdata/unixpath.golden");
        let mut n = 0;
        let mut bad = Vec::new();
        for line in golden.lines() {
            let (input, want) = line.rsplit_once(" => ").unwrap();
            let mut f: Vec<&str> = input.split(" | ").collect();
            let parts = f.len();
            f.extend(["", ""]);
            let got = match f[0] {
                "clean" => UNIX.clean(f[1]),
                "join" => UNIX.join(&f[1..parts]),
                "rel" if want == "!hang" => continue,
                "rel" => UNIX.rel(f[1], f[2]).unwrap_or("!err".into()),
                "dir" => UNIX.dir(f[1]),
                "base" => UNIX.base(f[1]),
                "isabs" => UNIX.is_abs(f[1]).to_string(),
                "vol" => UNIX.volume_name(f[1]),
                op => panic!("unknown op {op}"),
            };
            n += 1;
            if got != want {
                bad.push(format!("{input} => go {want:?}, rust {got:?}"));
            }
        }
        assert!(n > 10_000, "corpus too small: {n}");
        assert!(bad.is_empty(), "{} of {n} differ:\n{}", bad.len(), bad[..bad.len().min(30)].join("\n"));
    }

    /// Go 1.24's Rel never returns for a UNC share root against a path that
    /// climbs out of it (the goldens say `!hang`); rel loops the same way.
    /// Matched, not fixed (SPIKE-step2-platforms.md, Go bugs).
    #[test]
    fn rel_unc_hang_matches_go() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(WINDOWS.rel("\\\\host\\share", "\\\\host\\share\\.."));
        });
        assert!(rx.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "Go's Rel does not return here");
    }

    #[test]
    fn walk_symlinks_fake_fs() {
        use std::collections::HashMap;
        // /tmp -> /private/tmp (macOS), /private/tmp/l -> ../tmp/r, r a dir.
        let fs: HashMap<&str, (LKind, &str)> = [
            ("/tmp", (LKind::Symlink, "/private/tmp")),
            ("/private", (LKind::Dir, "")),
            ("/private/tmp", (LKind::Dir, "")),
            ("/private/tmp/l", (LKind::Symlink, "r")),
            ("/private/tmp/r", (LKind::Dir, "")),
            ("/private/tmp/r/F", (LKind::Other, "")),
        ]
        .into_iter()
        .collect();
        let lstat = |p: &str| -> std::io::Result<LKind> {
            match fs.get(p) {
                Some((LKind::Symlink, _)) => Ok(LKind::Symlink),
                Some((LKind::Dir, _)) => Ok(LKind::Dir),
                Some(_) => Ok(LKind::Other),
                None => Err(std::io::ErrorKind::NotFound.into()),
            }
        };
        let rl = |p: &str| -> std::io::Result<String> { Ok(fs[p].1.to_string()) };
        let w = |p: &str| walk_symlinks(UNIX, p, &lstat, &rl).ok();
        assert_eq!(w("/tmp/l/F").as_deref(), Some("/private/tmp/r/F"));
        assert_eq!(w("/tmp/./l/../l/F").as_deref(), Some("/private/tmp/r/F"));
        assert_eq!(w("/tmp/l/F/x"), None);
        assert_eq!(w("/tmp/missing"), None);
        assert_eq!(w("/").as_deref(), Some("/"));
    }

    #[test]
    fn equal_fold_like_go() {
        assert!(equal_fold("C:\\Projects", "c:\\projects"));
        assert!(equal_fold("Ünïcode", "üNÏCODE"));
        assert!(!equal_fold("a", "b"));
        assert!(!equal_fold("ab", "a"));
        assert!(equal_fold("\u{212A}elvin", "kelvin"));
    }

    /// The repo-relative path helpers: Rel, Abs, FromUser.
    #[test]
    fn rpath_helpers() {
        let root = OS.join(&["r", "repo"]);
        assert_eq!(
            OS.rpath_rel(&root, &OS.join(&[&root, "internal", "plan", "plan.go"])).as_deref(),
            Some("internal/plan/plan.go")
        );
        assert_eq!(OS.rpath_rel(&root, &root).as_deref(), Some("."));
        assert_eq!(OS.rpath_abs("root", "a/b/c.go"), OS.join(&["root", "a", "b", "c.go"]));
        for (input, flavor, want) in [
            (r"internal\plan", WINDOWS, "internal/plan"),
            (r"internal\plan\x.go:Sym", WINDOWS, "internal/plan/x.go:Sym"),
            ("internal/plan", WINDOWS, "internal/plan"),
            (r"a\b", UNIX, r"a\b"),
        ] {
            assert_eq!(flavor.from_user(input), want, "{input:?}");
        }
    }
}
