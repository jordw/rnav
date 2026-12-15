//! Path handling for the host OS.
//!
//! Paths are `String`s holding raw path bytes in `bstr`'s lossless encoding:
//! raw bytes on Unix, WTF-8 on Windows. The string algebra only looks at
//! ASCII separators and prefixes, so it runs on the encoded form; file system
//! calls decode with `bstr::os`.

#![allow(clippy::wrong_self_convention)]

use std::path::{Path, PathBuf};

/// Path helpers for the current platform.
#[derive(Clone, Copy, Debug)]
pub struct Os;

pub const OS: Os = Os;

#[cfg(not(windows))]
fn separator() -> u8 {
    b'/'
}

#[cfg(windows)]
fn separator() -> u8 {
    b'\\'
}

#[cfg(not(windows))]
fn is_sep(c: u8) -> bool {
    c == b'/'
}

#[cfg(windows)]
fn is_sep(c: u8) -> bool {
    c == b'/' || c == b'\\'
}

fn upper(c: u8) -> u8 {
    c.to_ascii_uppercase()
}

fn has_prefix_fold(p: &[u8], prefix: &[u8]) -> bool {
    if p.len() < prefix.len() {
        return false;
    }
    for i in 0..prefix.len() {
        if is_sep(prefix[i]) {
            if !is_sep(p[i]) {
                return false;
            }
        } else if upper(prefix[i]) != upper(p[i]) {
            return false;
        }
    }
    p.len() <= prefix.len() || is_sep(p[prefix.len()])
}

fn unc_len(p: &[u8], prefix_len: usize) -> usize {
    let mut count = 0;
    for (i, &c) in p.iter().enumerate().skip(prefix_len) {
        if is_sep(c) {
            count += 1;
            if count == 2 {
                return i;
            }
        }
    }
    p.len()
}

/// The length of a Windows volume prefix (`C:`, `\\host\share`, `\\?\...`);
/// 0 on Unix.
pub fn volume_name_len(p: &str) -> usize {
    if !cfg!(windows) {
        return 0;
    }
    let p = p.as_bytes();
    if p.len() >= 2 && p[1] == b':' {
        return 2;
    }
    if p.is_empty() || !is_sep(p[0]) {
        return 0;
    }
    if has_prefix_fold(p, b"\\\\.\\UNC") {
        return unc_len(p, b"\\\\.\\UNC\\".len());
    }
    if has_prefix_fold(p, b"\\\\.") || has_prefix_fold(p, b"\\\\?") || has_prefix_fold(p, b"\\??") {
        if p.len() == 3 {
            return 3;
        }
        let rest = &p[4..];
        return match rest.iter().position(|&c| is_sep(c)) {
            None => p.len(),
            Some(i) => 4 + i,
        };
    }
    if p.len() >= 2 && is_sep(p[1]) {
        return unc_len(p, 2);
    }
    0
}

pub fn volume_name(p: &str) -> String {
    OS.from_slash(&p[..volume_name_len(p)])
}

pub fn is_abs(p: &str) -> bool {
    if !cfg!(windows) {
        return p.starts_with('/');
    }
    let l = volume_name_len(p);
    if l == 0 {
        return false;
    }
    let b = p.as_bytes();
    if is_sep(b[0]) && is_sep(b[1]) {
        return true;
    }
    let rest = &b[l..];
    !rest.is_empty() && is_sep(rest[0])
}

/// Windows path in slash form.
pub fn to_slash(p: &str) -> String {
    if cfg!(windows) {
        p.replace('\\', "/")
    } else {
        p.to_string()
    }
}

/// Slash path in OS form.
pub fn from_slash(p: &str) -> String {
    if cfg!(windows) {
        p.replace('/', "\\")
    } else {
        p.to_string()
    }
}

/// Lexical clean: collapses repeated separators and `.`, resolves `..` where
/// possible, and keeps the result relative or rooted as the input was.
pub fn clean(original: &str) -> String {
    let ob = original.as_bytes();
    let vol_len = volume_name_len(original);
    let path = &ob[vol_len..];
    if path.is_empty() {
        if vol_len > 1 && is_sep(ob[0]) && is_sep(ob[1]) {
            return from_slash(original);
        }
        return format!("{original}.");
    }
    let sep = separator();
    let rooted = is_sep(path[0]);
    let n = path.len();
    let mut out: Vec<u8> = Vec::with_capacity(n + vol_len);
    let mut r = 0;
    let mut dotdot = 0;
    if rooted {
        out.push(sep);
        r = 1;
        dotdot = 1;
    }
    while r < n {
        if is_sep(path[r]) || (path[r] == b'.' && (r + 1 == n || is_sep(path[r + 1]))) {
            r += 1;
        } else if path[r] == b'.' && path[r + 1] == b'.' && (r + 2 == n || is_sep(path[r + 2])) {
            r += 2;
            if out.len() > dotdot {
                while out.len() > dotdot && !is_sep(out[out.len() - 1]) {
                    out.pop();
                }
                if out.len() > dotdot && out[out.len() - 1] == sep {
                    out.pop();
                }
            } else if !rooted {
                if !out.is_empty() {
                    out.push(sep);
                }
                out.extend_from_slice(b"..");
                dotdot = out.len();
            }
        } else {
            if (rooted && out.len() != 1) || (!rooted && !out.is_empty()) {
                out.push(sep);
            }
            while r < n && !is_sep(path[r]) {
                out.push(path[r]);
                r += 1;
            }
        }
    }
    if out.is_empty() {
        out.push(b'.');
    }
    #[cfg(windows)]
    post_clean(&mut out);
    let mut res = Vec::with_capacity(vol_len + out.len());
    res.extend_from_slice(&ob[..vol_len]);
    res.extend_from_slice(&out);
    from_slash(&String::from_utf8(res).expect("path ops keep UTF-8"))
}

#[cfg(windows)]
fn post_clean(out: &mut Vec<u8>) {
    // A drive-like name in a relative path must not become an absolute drive
    // path: `c:` becomes `.\c:`, `??` becomes `\??` -> `.\??`.
    for &c in out.iter() {
        if is_sep(c) {
            break;
        }
        if c == b':' {
            out.splice(0..0, [b'.', separator()]);
            return;
        }
    }
    if out.len() >= 3 && is_sep(out[0]) && out[1] == b'?' && out[2] == b'?' {
        out.splice(0..0, [separator(), b'.']);
    }
}

/// Join path elements with the host separator, then clean.
pub fn join(elems: &[&str]) -> String {
    if !cfg!(windows) {
        return match elems.iter().position(|e| !e.is_empty()) {
            Some(i) => clean(&elems[i..].join("/")),
            None => String::new(),
        };
    }
    let mut b: Vec<u8> = Vec::new();
    let mut last: u8 = 0;
    for e in elems {
        let mut e = e.as_bytes();
        if b.is_empty() {
        } else if is_sep(last) {
            while !e.is_empty() && is_sep(e[0]) {
                e = &e[1..];
            }
            if b.len() == 1 && e.starts_with(b"??") && (e.len() == 2 || is_sep(e[2])) {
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
    clean(&String::from_utf8(b).expect("path ops keep UTF-8"))
}

fn same_word(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        equal_fold(a, b)
    } else {
        a == b
    }
}

/// Relative path from `basepath` to `targpath`; None when they cannot be
/// expressed relatively (different roots).
pub fn rel(basepath: &str, targpath: &str) -> Option<String> {
    let base_vol = volume_name(basepath);
    let targ_vol = volume_name(targpath);
    let base_c = clean(basepath);
    let targ_c = clean(targpath);
    if same_word(&targ_c, &base_c) {
        return Some(".".into());
    }
    let sep = separator();
    let mut base = &base_c[base_vol.len()..];
    let targ = &targ_c[targ_vol.len()..];
    let sep_s = if cfg!(windows) { "\\" } else { "/" };
    if base == "." {
        base = "";
    } else if base.is_empty() && volume_name_len(&base_vol) > 2 {
        base = sep_s;
    }
    let base_slashed = base.as_bytes().first() == Some(&sep);
    let targ_slashed = targ.as_bytes().first() == Some(&sep);
    if base_slashed != targ_slashed || !same_word(&base_vol, &targ_vol) {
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
        if !same_word(&targ[t0..ti], &base[b0..bi]) {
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

/// Parent directory, cleaned.
pub fn dir(p: &str) -> String {
    let vol = volume_name(p);
    let vl = volume_name_len(p);
    let b = p.as_bytes();
    let mut i = b.len() as isize - 1;
    while i >= vl as isize && !is_sep(b[i as usize]) {
        i -= 1;
    }
    let d = clean(&p[vl..(i + 1) as usize]);
    if d == "." && vl > 2 {
        return vol;
    }
    vol + &d
}

/// Last path element.
pub fn base(p: &str) -> String {
    if p.is_empty() {
        return ".".into();
    }
    let mut p = p;
    while !p.is_empty() && is_sep(*p.as_bytes().last().unwrap()) {
        p = &p[..p.len() - 1];
    }
    p = &p[volume_name_len(p)..];
    if let Some(i) = p.bytes().rposition(is_sep) {
        p = &p[i + 1..];
    }
    if p.is_empty() {
        return (separator() as char).to_string();
    }
    p.to_string()
}

/// A path as the user typed it in slash form.
pub fn from_user(p: &str) -> String {
    if cfg!(windows) {
        p.replace('\\', "/")
    } else {
        p.to_string()
    }
}

/// Relative path in slash form.
pub fn rpath_rel(root: &str, target: &str) -> Option<String> {
    rel(root, target).map(|r| to_slash(&r))
}

/// A repo-relative slash path joined onto root, OS form.
pub fn rpath_abs(root: &str, rel: &str) -> String {
    join(&[root, &from_slash(rel)])
}

impl Os {
    pub fn separator(self) -> u8 {
        separator()
    }

    pub fn is_sep(self, c: u8) -> bool {
        is_sep(c)
    }

    pub fn is_abs(self, p: &str) -> bool {
        is_abs(p)
    }

    pub fn to_slash(self, p: &str) -> String {
        to_slash(p)
    }

    pub fn from_slash(self, p: &str) -> String {
        from_slash(p)
    }

    pub fn clean(self, p: &str) -> String {
        clean(p)
    }

    pub fn join(self, elems: &[&str]) -> String {
        join(elems)
    }

    pub fn dir(self, p: &str) -> String {
        dir(p)
    }

    pub fn base(self, p: &str) -> String {
        base(p)
    }

    pub fn from_user(self, p: &str) -> String {
        from_user(p)
    }

    pub fn rpath_rel(self, root: &str, target: &str) -> Option<String> {
        rpath_rel(root, target)
    }

    pub fn rpath_abs(self, root: &str, rel: &str) -> String {
        rpath_abs(root, rel)
    }

    pub fn windows(self) -> bool {
        cfg!(windows)
    }
}

/// Orders two repo-relative slash paths as absolute OS paths do (Windows
/// treats `/` as `\`).
pub fn os_path_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    if !cfg!(windows) {
        return crate::bstr::cmp(a, b);
    }
    let m = |c: &u8| if *c == b'/' { b'\\' } else { *c };
    crate::bstr::dec(a).iter().map(m).cmp(crate::bstr::dec(b).iter().map(m))
}

/// Case-insensitive comparison for Windows paths.
pub fn equal_fold(a: &str, b: &str) -> bool {
    let mut ia = crate::bstr::lossy_chars(a);
    let mut ib = crate::bstr::lossy_chars(b);
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) => {
                if x == y {
                    continue;
                }
                if x.to_lowercase().eq(y.to_lowercase()) {
                    continue;
                }
                return false;
            }
            _ => return false,
        }
    }
}

// ------------------------------------------------------------ filesystem

/// A path as a `bstr`-encoded string.
pub fn path_string(p: &Path) -> String {
    crate::bstr::from_path(p)
}

/// The OS current directory.
pub fn getwd() -> std::io::Result<PathBuf> {
    std::env::current_dir()
}

/// `$HOME` (Unix) or `%USERPROFILE%` (Windows); None when unset or empty.
pub fn user_home_dir() -> Option<String> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).filter(|v| !v.is_empty()).map(|v| path_string(Path::new(&v)))
}

/// Absolute, cleaned path.
pub fn abs(p: &str) -> Option<String> {
    if is_abs(p) {
        return Some(clean(p));
    }
    let wd = getwd().ok()?;
    Some(join(&[&path_string(&wd), p]))
}

#[derive(Debug, PartialEq, Eq)]
pub enum LKind {
    Symlink,
    Dir,
    Other,
}

/// `lstat`: is the path a symlink, directory, or something else?
pub fn lstat_kind(p: &str) -> std::io::Result<LKind> {
    let md = std::fs::symlink_metadata(crate::bstr::os(p))?;
    let ft = md.file_type();
    if ft.is_symlink() {
        Ok(LKind::Symlink)
    } else if ft.is_dir() {
        Ok(LKind::Dir)
    } else {
        Ok(LKind::Other)
    }
}

/// Read a symlink's target.
pub fn readlink(p: &str) -> std::io::Result<String> {
    let t = path_string(&std::fs::read_link(crate::bstr::os(p))?);
    #[cfg(windows)]
    if let Some(rest) = t.strip_prefix("\\\\?\\") {
        let r = rest.as_bytes();
        if r.len() >= 2 && r[1] == b':' {
            return Ok(rest.to_string());
        }
        if let Some(unc) = rest.strip_prefix("UNC\\") {
            return Ok(format!("\\\\{unc}"));
        }
    }
    Ok(t)
}

/// Resolve symlinks element by element, keeping the spelling given.
fn walk_symlinks(
    path: &str,
    lstat: &dyn Fn(&str) -> std::io::Result<LKind>,
    readlink: &dyn Fn(&str) -> std::io::Result<String>,
) -> std::io::Result<String> {
    let mut path = path.to_string();
    let sep = if cfg!(windows) { "\\" } else { "/" };
    let mut vol_len = volume_name_len(&path);
    if vol_len < path.len() && is_sep(path.as_bytes()[vol_len]) {
        vol_len += 1;
    }
    let mut vol = path[..vol_len].to_string();
    let mut dest = vol.clone();
    let mut links = 0;
    let mut start = vol_len;
    let mut end;
    let last_sep = |d: &str, vol_len: usize| -> Option<usize> {
        let b = d.as_bytes();
        (vol_len..b.len()).rev().find(|&r| is_sep(b[r]))
    };
    while start < path.len() {
        let b = path.as_bytes();
        while start < b.len() && is_sep(b[start]) {
            start += 1;
        }
        end = start;
        while end < b.len() && !is_sep(b[end]) {
            end += 1;
        }
        let is_windows_dot = cfg!(windows) && &path[volume_name_len(&path)..] == ".";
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
        if dest.len() > volume_name_len(&dest) && !is_sep(*dest.as_bytes().last().unwrap()) {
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
            return Err(std::io::Error::other("too many levels of symbolic links"));
        }
        let link = readlink(&dest)?;
        if is_windows_dot && !is_abs(&link) {
            break;
        }
        path = format!("{}{}", link, &path[end..]);
        let v = volume_name_len(&link);
        let lb = link.as_bytes();
        if v > 0 {
            let mut v = v;
            if v < lb.len() && is_sep(lb[v]) {
                v += 1;
            }
            vol = link[..v].to_string();
            dest = vol.clone();
            end = dest.len();
        } else if !lb.is_empty() && is_sep(lb[0]) {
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
    Ok(clean(&dest))
}

/// Resolve symlinks in a path; None when the path cannot be resolved.
pub fn eval_symlinks(path: &str) -> Option<String> {
    walk_symlinks(path, &lstat_kind, &readlink).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_join_rel_base() {
        assert_eq!(clean("a/b/../c"), from_slash("a/c"));
        assert_eq!(clean("/a/./b/"), from_slash("/a/b"));
        assert_eq!(clean(""), ".");
        assert_eq!(join(&["a", "b"]), "a/b".replace('/', &(separator() as char).to_string()));
        assert_eq!(base("/a/b/c.go"), "c.go");
        assert_eq!(dir("/a/b/c.go"), "/a/b".replace('/', &(separator() as char).to_string()));
        #[cfg(not(windows))]
        {
            assert_eq!(rel("/a/b", "/a/b/c/d").as_deref(), Some("c/d"));
            assert_eq!(rel("a/b/c", "a/c/d").as_deref(), Some("../../c/d"));
            assert_eq!(rpath_rel("/repo", "/repo/src/a.rs").as_deref(), Some("src/a.rs"));
        }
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
            match fs.get(to_slash(p).as_str()) {
                Some((LKind::Symlink, _)) => Ok(LKind::Symlink),
                Some((LKind::Dir, _)) => Ok(LKind::Dir),
                Some(_) => Ok(LKind::Other),
                None => Err(std::io::ErrorKind::NotFound.into()),
            }
        };
        let rl = |p: &str| -> std::io::Result<String> { Ok(fs[to_slash(p).as_str()].1.to_string()) };
        let w = |p: &str| walk_symlinks(p, &lstat, &rl).ok().map(|path| to_slash(&path));
        assert_eq!(w("/tmp/l/F").as_deref(), Some("/private/tmp/r/F"));
        assert_eq!(w("/tmp/./l/../l/F").as_deref(), Some("/private/tmp/r/F"));
        assert_eq!(w("/tmp/l/F/x"), None);
        assert_eq!(w("/tmp/missing"), None);
        assert_eq!(w("/").as_deref(), Some("/"));
    }

    #[test]
    fn rpath_helpers() {
        let root = OS.join(&["r", "repo"]);
        assert_eq!(
            OS.rpath_rel(&root, &OS.join(&[&root, "internal", "plan", "plan.go"])).as_deref(),
            Some("internal/plan/plan.go")
        );
        assert_eq!(OS.rpath_rel(&root, &root).as_deref(), Some("."));
        assert_eq!(OS.rpath_abs("root", "a/b/c.go"), OS.join(&["root", "a", "b", "c.go"]));
    }
}
