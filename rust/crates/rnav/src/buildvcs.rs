//! `rnav version`'s string, computed at build time exactly as the Go rnav's
//! is (main.go's versionString over -ldflags and debug.ReadBuildInfo).
//!
//! build.rs includes this file (`#[path]`) and bakes the result into the
//! binary as RNAV_VERSION_STRING; the crate includes it too, for its tests and
//! the `__buildvcs` hook (scripts/rs-version-check runs both against `go
//! build` on scratch repositories). It uses std only.
//!
//! - **Release builds** set `RNAV_VERSION=<tag>` (scripts/release-build), as
//!   Go's are linked with `-X main.version=<tag>`: `rnav <tag>`.
//! - **Dev builds** (RNAV_VERSION unset or empty) get what `go build` (Go
//!   1.24, -buildvcs=auto) stamps into a binary built from the same git
//!   checkout, rendered as versionString does:
//!   - the module version Go derives from the checkout (cmd/go's
//!     setBuildInfo → modfetch's codeRepo.convert on the local repo): the
//!     highest canonical v0/v1 semver tag on HEAD, else a pseudo-version
//!     `v0.0.0-<UTC commit time>-<rev12>` or, above the highest such tag
//!     merged into HEAD, `vX.Y.(Z+1)-0.<time>-<rev12>` (`vX.Y.Z-pre.0.<time>-
//!     <rev12>` for a prerelease), plus `+dirty` when `git status
//!     --porcelain` prints anything: `rnav v0.0.0-20261206024640-7e2e30ee1ceb`;
//!   - `rnav devel <rev12>[-dirty]` when modfetch fails on the checkout
//!     (git failing after `git status` worked);
//!   - `rnav (devel, unknown revision)` outside a git checkout, without git,
//!     or before the first commit.
//!
//!   Not modelled (none applies to this repo): retracted versions (go.mod
//!   retract directives), +incompatible versions of a repo without go.mod,
//!   a module in a subdirectory of its repo (tag prefixes), and v2+ module
//!   paths.
//!
//! A dev build's string is fixed when build.rs last ran: build.rs reruns when
//! HEAD, a ref or the tags move (a commit, a checkout, a tag), not on an
//! edit, so `+dirty` can lag behind Go's (which asks git on every build;
//! `touch rust/crates/rnav/build.rs` refreshes it). Release builds never
//! depend on git.

use std::cmp::Ordering;
use std::path::Path;
use std::process::{Command, Stdio};

/// versionString(ldflags, ReadBuildInfo) for a build of `dir`'s checkout.
/// `ldflags` is RNAV_VERSION (the -X main.version value).
pub fn version_string(ldflags: &str, dir: &Path) -> String {
    if !ldflags.is_empty() {
        return format!("rnav {ldflags}");
    }
    let Some(st) = vcs_status(dir) else {
        return "rnav (devel, unknown revision)".into();
    };
    if let Some(v) = &st.version {
        return format!("rnav {v}");
    }
    match &st.revision {
        Some(rev) => {
            let short = if rev.len() > 12 { &rev[..12] } else { rev };
            format!("rnav devel {short}{}", if st.modified { "-dirty" } else { "" })
        }
        None => "rnav (devel, unknown revision)".into(),
    }
}

/// What `go build` records: vcs.revision, vcs.modified, and Main.Version
/// when modfetch could derive one.
pub struct Status {
    pub revision: Option<String>,
    pub modified: bool,
    pub version: Option<String>,
}

/// What build.rs watches: HEAD, packed-refs and refs/ (a commit, a
/// checkout, a tag). Not the index: `git status` rewrites it, and the
/// crate's ~45 s release rebuild would follow every one.
pub fn watch_paths(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for (arg, files) in [("--git-dir", &["HEAD"][..]), ("--git-common-dir", &["packed-refs", "refs"][..])] {
        if let Some(d) = git(dir, &["rev-parse", arg]) {
            let d = String::from_utf8_lossy(&d).trim().to_string();
            let d = if Path::new(&d).is_absolute() { Path::new(&d).to_path_buf() } else { dir.join(d) };
            for f in files {
                out.push(d.join(f).to_string_lossy().into_owned());
            }
        }
    }
    out
}

/// `git <args>` in `dir`: stdout when it exits 0. GIT_OPTIONAL_LOCKS=0:
/// `git status` must not rewrite the index (the output is the same).
fn git(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

/// cmd/go's VCS stamping (vcs.gitStatus, then modfetch on the local repo).
/// None: no stamp (not a git checkout, no git, or git failing where Go's
/// build would fail).
pub fn vcs_status(dir: &Path) -> Option<Status> {
    let top = git(dir, &["rev-parse", "--show-toplevel"])?;
    let top = String::from_utf8(top).ok()?;
    let top = Path::new(top.trim_end_matches(['\n', '\r']));
    let status = git(top, &["status", "--porcelain"])?;
    let modified = !status.is_empty();
    let log = git(top, &["-c", "log.showsignature=false", "log", "-1", "--format=%H:%ct"]);
    let (rev, time) = match log {
        None if !modified => return None,
        None => (None, 0),
        Some(out) => {
            let s = String::from_utf8(out).ok()?;
            let (h, t) = s.trim().split_once(':')?;
            (Some(h.to_string()), t.parse::<i64>().ok()?)
        }
    };
    let version =
        rev.as_deref().and_then(|r| module_version(top, r, time)).map(|v| if modified { v + "+dirty" } else { v });
    Some(Status { revision: rev, modified, version })
}

/// codeRepo.Stat(rev) → convert for a module at the repo root whose path has
/// no major suffix (canonical tags v0.x and v1.x only). None where Stat fails.
fn module_version(top: &Path, rev: &str, time: i64) -> Option<String> {
    // statLocal: the tags decorating the commit.
    let out = git(
        top,
        &["-c", "log.showsignature=false", "log", "--no-decorate", "-n1", "--format=format:%H %ct %D", rev, "--"],
    )?;
    let out = String::from_utf8_lossy(&out).into_owned();
    let f: Vec<&str> = out.split_whitespace().collect();
    let mut tags = Vec::new();
    let mut i = 2;
    while i < f.len() {
        if f[i] == "tag:" {
            i += 1;
            if i < f.len() {
                tags.push(f[i].trim_end_matches(',').to_string());
            }
        }
        i += 1;
    }
    tags.sort();
    tags.dedup();
    let short = &rev[..rev.len().min(12)];
    let mut highest = String::new();
    for t in &tags {
        let (v, canonical) = tag_to_version(t);
        if canonical && compare(&highest, &v) == Ordering::Less && major_ok(&v) {
            highest = v;
        }
    }
    if !highest.is_empty() {
        return Some(highest);
    }
    // RecentTag: the highest allowed tag merged into rev.
    let out = git(top, &["for-each-ref", "--format", "%(refname)", "refs/tags", "--merged", rev])?;
    let out = String::from_utf8_lossy(&out).into_owned();
    let mut best = String::new();
    for line in out.split('\n') {
        let Some(tag) = line.trim().strip_prefix("refs/tags/") else { continue };
        let (v, _) = tag_to_version(tag);
        if v.is_empty() || !major_ok(&v) {
            continue;
        }
        if compare(tag, &best) == Ordering::Greater {
            best = tag.to_string();
        }
    }
    if best.is_empty() {
        // No base. Go would then list the remote's tags, but in local-only
        // mode loadRefs returns none, so the base stays empty.
        return Some(pseudo_version("", time, short));
    }
    let (base, _) = tag_to_version(&best);
    Some(pseudo_version(&base, time, short))
}

/// MatchPathMajor(v, "") for a module path without a major suffix.
fn major_ok(v: &str) -> bool {
    let m = major(v);
    m == "v0" || m == "v1"
}

/// tagToVersion with no tag prefix: (canonical version, tag is exactly it).
fn tag_to_version(tag: &str) -> (String, bool) {
    if is_pseudo_version(tag) {
        return (String::new(), false);
    }
    let v = canonical(tag);
    if v.is_empty() || !tag.starts_with(&v) {
        return (String::new(), false);
    }
    let c = v == tag;
    (v, c)
}

/// module.PseudoVersion("v0", older, t, rev).
pub fn pseudo_version(older: &str, t: i64, rev: &str) -> String {
    let segment = format!("{}-{rev}", utc_stamp(t));
    let build = parse(older).map(|p| p.build).unwrap_or_default();
    let older = canonical(older);
    if older.is_empty() {
        return format!("v0.0.0-{segment}");
    }
    if !parse(&older).map(|p| p.prerelease).unwrap_or_default().is_empty() {
        return format!("{older}.0.{segment}{build}");
    }
    let i = older.rfind('.').unwrap() + 1;
    format!("{}{}-0.{segment}{build}", &older[..i], inc_decimal(&older[i..]))
}

/// "20060102150405" of a Unix time, UTC.
pub fn utc_stamp(t: i64) -> String {
    let days = t.div_euclid(86400);
    let secs = t.rem_euclid(86400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}{:02}{:02}{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// module's incDecimal: a decimal string plus one.
fn inc_decimal(s: &str) -> String {
    let mut b: Vec<u8> = s.bytes().collect();
    let mut i = b.len();
    while i > 0 && b[i - 1] == b'9' {
        b[i - 1] = b'0';
        i -= 1;
    }
    if i > 0 {
        b[i - 1] += 1;
    } else {
        b.insert(0, b'1');
    }
    String::from_utf8(b).unwrap()
}

// ---------------------------------------------------------------- semver
// golang.org/x/mod/semver, the parts modfetch uses.

#[derive(Default)]
struct Parsed {
    major: String,
    minor: String,
    patch: String,
    short: &'static str,
    prerelease: String,
    build: String,
}

fn parse(v: &str) -> Option<Parsed> {
    let v = v.strip_prefix('v')?;
    let mut p = Parsed::default();
    let (major, mut v) = parse_int(v)?;
    p.major = major.into();
    if v.is_empty() {
        p.minor = "0".into();
        p.patch = "0".into();
        p.short = ".0.0";
        return Some(p);
    }
    v = v.strip_prefix('.')?;
    let (minor, rest) = parse_int(v)?;
    p.minor = minor.into();
    v = rest;
    if v.is_empty() {
        p.patch = "0".into();
        p.short = ".0";
        return Some(p);
    }
    v = v.strip_prefix('.')?;
    let (patch, rest) = parse_int(v)?;
    p.patch = patch.into();
    v = rest;
    if v.starts_with('-') {
        let (pre, rest) = parse_prerelease(v)?;
        p.prerelease = pre.into();
        v = rest;
    }
    if v.starts_with('+') {
        let (b, rest) = parse_build(v)?;
        p.build = b.into();
        v = rest;
    }
    v.is_empty().then_some(p)
}

fn parse_int(v: &str) -> Option<(&str, &str)> {
    let b = v.as_bytes();
    if b.is_empty() || !b[0].is_ascii_digit() {
        return None;
    }
    let i = b.iter().position(|c| !c.is_ascii_digit()).unwrap_or(b.len());
    if b[0] == b'0' && i != 1 {
        return None;
    }
    Some((&v[..i], &v[i..]))
}

fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-'
}

fn is_bad_num(s: &[u8]) -> bool {
    s.len() > 1 && s[0] == b'0' && s.iter().all(u8::is_ascii_digit)
}

fn parse_prerelease(v: &str) -> Option<(&str, &str)> {
    let b = v.as_bytes();
    let mut i = 1;
    let mut start = 1;
    while i < b.len() && b[i] != b'+' {
        if !is_ident_char(b[i]) && b[i] != b'.' {
            return None;
        }
        if b[i] == b'.' {
            if start == i || is_bad_num(&b[start..i]) {
                return None;
            }
            start = i + 1;
        }
        i += 1;
    }
    if start == i || is_bad_num(&b[start..i]) {
        return None;
    }
    Some((&v[..i], &v[i..]))
}

fn parse_build(v: &str) -> Option<(&str, &str)> {
    let b = v.as_bytes();
    let mut i = 1;
    let mut start = 1;
    while i < b.len() {
        if !is_ident_char(b[i]) && b[i] != b'.' {
            return None;
        }
        if b[i] == b'.' {
            if start == i {
                return None;
            }
            start = i + 1;
        }
        i += 1;
    }
    if start == i {
        return None;
    }
    Some((&v[..i], &v[i..]))
}

/// semver.Canonical: vMAJOR.MINOR.PATCH[-pre], build dropped; "" if invalid.
pub fn canonical(v: &str) -> String {
    let Some(p) = parse(v) else { return String::new() };
    if !p.build.is_empty() {
        return v[..v.len() - p.build.len()].to_string();
    }
    if !p.short.is_empty() {
        return format!("{v}{}", p.short);
    }
    v.to_string()
}

/// semver.Major: "vN", or "" if invalid.
fn major(v: &str) -> String {
    parse(v).map(|p| format!("v{}", p.major)).unwrap_or_default()
}

/// semver.Compare: an invalid version is less than every valid one and
/// equal to other invalid ones.
pub fn compare(v: &str, w: &str) -> Ordering {
    match (parse(v), parse(w)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(a), Some(b)) => cmp_int(&a.major, &b.major)
            .then_with(|| cmp_int(&a.minor, &b.minor))
            .then_with(|| cmp_int(&a.patch, &b.patch))
            .then_with(|| cmp_prerelease(&a.prerelease, &b.prerelease)),
    }
}

fn cmp_int(x: &str, y: &str) -> Ordering {
    x.len().cmp(&y.len()).then_with(|| x.cmp(y))
}

fn cmp_prerelease(x: &str, y: &str) -> Ordering {
    if x == y {
        return Ordering::Equal;
    }
    if x.is_empty() {
        return Ordering::Greater;
    }
    if y.is_empty() {
        return Ordering::Less;
    }
    let (mut x, mut y) = (&x[1..], &y[1..]);
    while !x.is_empty() && !y.is_empty() {
        let (dx, rx) = x.split_once('.').unwrap_or((x, ""));
        let (dy, ry) = y.split_once('.').unwrap_or((y, ""));
        if dx != dy {
            let nx = dx.bytes().all(|c| c.is_ascii_digit());
            let ny = dy.bytes().all(|c| c.is_ascii_digit());
            if nx != ny {
                return if nx { Ordering::Less } else { Ordering::Greater };
            }
            if nx {
                return cmp_int(dx, dy);
            }
            return dx.cmp(dy);
        }
        // Go's nextIdent leaves the '.' on the rest.
        x = rx;
        y = ry;
        if x.is_empty() != y.is_empty() {
            break;
        }
    }
    if x.is_empty() && y.is_empty() {
        Ordering::Equal
    } else if x.is_empty() {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

/// module.IsPseudoVersion: at least two '-', valid semver, and the shape
/// `^v[0-9]+\.(0\.0-|\d+\.\d+-([^+]*\.)?0\.)\d{14}-[A-Za-z0-9]+(\+[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$`.
pub fn is_pseudo_version(v: &str) -> bool {
    v.matches('-').count() >= 2 && parse(v).is_some() && pseudo_shape(v)
}

fn pseudo_shape(v: &str) -> bool {
    let b = v.as_bytes();
    let digits = |i: usize| b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    if b.first() != Some(&b'v') {
        return false;
    }
    let n = digits(1);
    if n == 0 || b.get(1 + n) != Some(&b'.') {
        return false;
    }
    let i = 2 + n;
    // The rest after "vN." must be `0.0-<tail>` or `\d+.\d+-([^+]*.)?0.<tail>`,
    // with <tail> = `\d{14}-[A-Za-z0-9]+(+build)?`.
    let tail_ok = |t: &[u8]| -> bool {
        if t.len() < 16 || !t[..14].iter().all(u8::is_ascii_digit) || t[14] != b'-' {
            return false;
        }
        let r = &t[15..];
        let k = r.iter().take_while(|c| c.is_ascii_alphanumeric()).count();
        if k == 0 {
            return false;
        }
        let rest = &r[k..];
        if rest.is_empty() {
            return true;
        }
        if rest[0] != b'+' {
            return false;
        }
        rest[1..].split(|&c| c == b'.').all(|s| !s.is_empty() && s.iter().all(|&c| is_ident_char(c)))
    };
    if b[i..].starts_with(b"0.0-") && tail_ok(&b[i + 4..]) {
        return true;
    }
    let m = digits(i);
    if m == 0 || b.get(i + m) != Some(&b'.') {
        return false;
    }
    let j = i + m + 1;
    let p = digits(j);
    if p == 0 || b.get(j + p) != Some(&b'-') {
        return false;
    }
    let k = j + p + 1;
    // ([^+]*\.)?0\.<tail>: "0." right here, or after any run without '+'
    // ending in '.'.
    if b[k..].starts_with(b"0.") && tail_ok(&b[k + 2..]) {
        return true;
    }
    let mut q = k;
    while q < b.len() && b[q] != b'+' {
        if b[q] == b'.' && b[q + 1..].starts_with(b"0.") && tail_ok(&b[q + 3..]) {
            return true;
        }
        q += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_canonical_and_compare() {
        // golang.org/x/mod/semver's test table, the cases modfetch meets.
        for (v, c) in [
            ("bad", ""),
            ("v1-alpha.beta.gamma", ""),
            ("v1-pre", ""),
            ("v1+meta", ""),
            ("v1-pre+meta", ""),
            ("v1.2-pre", ""),
            ("v1.2-pre+meta", ""),
            ("v1.0.0-alpha", "v1.0.0-alpha"),
            ("v1.0.0-alpha.1", "v1.0.0-alpha.1"),
            ("v1.0.0-alpha.beta", "v1.0.0-alpha.beta"),
            ("v1.0.0-beta", "v1.0.0-beta"),
            ("v1.0.0-beta.2", "v1.0.0-beta.2"),
            ("v1.0.0-beta.11", "v1.0.0-beta.11"),
            ("v1.0.0-rc.1", "v1.0.0-rc.1"),
            ("v1", "v1.0.0"),
            ("v1.0", "v1.0.0"),
            ("v1.0.0", "v1.0.0"),
            ("v1.2", "v1.2.0"),
            ("v1.2.0", "v1.2.0"),
            ("v1.2.3-456", "v1.2.3-456"),
            ("v1.2.3-456.789", "v1.2.3-456.789"),
            ("v1.2.3-456-789", "v1.2.3-456-789"),
            ("v1.2.3-456a", "v1.2.3-456a"),
            ("v1.2.3-pre", "v1.2.3-pre"),
            ("v1.2.3-pre+meta", "v1.2.3-pre"),
            ("v1.2.3-pre.1", "v1.2.3-pre.1"),
            ("v1.2.3-zzz", "v1.2.3-zzz"),
            ("v1.2.3", "v1.2.3"),
            ("v1.2.3+meta", "v1.2.3"),
            ("v1.2.3+meta-pre", "v1.2.3"),
            ("v1.2.3+meta-pre.sha.256a", "v1.2.3"),
            ("v1.2.3-01", ""),
            ("v01.2.3", ""),
            ("1.2.3", ""),
        ] {
            assert_eq!(canonical(v), c, "{v}");
        }
        let order = [
            "v1.0.0-alpha",
            "v1.0.0-alpha.1",
            "v1.0.0-alpha.beta",
            "v1.0.0-beta",
            "v1.0.0-beta.2",
            "v1.0.0-beta.11",
            "v1.0.0-rc.1",
            "v1.0.0",
            "v1.2.0",
            "v1.2.3-456",
            "v1.2.3-456.789",
            "v1.2.3-456-789",
            "v1.2.3-456a",
            "v1.2.3-pre",
            "v1.2.3-pre.1",
            "v1.2.3-zzz",
            "v1.2.3",
            "v1.10.0",
        ];
        for (i, a) in order.iter().enumerate() {
            for (j, b) in order.iter().enumerate() {
                assert_eq!(compare(a, b), i.cmp(&j), "{a} vs {b}");
            }
        }
        assert_eq!(compare("v1.2.3+a", "v1.2.3+b"), Ordering::Equal);
        assert_eq!(compare("bad", ""), Ordering::Equal);
        assert_eq!(compare("", "v0.0.1"), Ordering::Less);
    }

    #[test]
    fn pseudo_versions() {
        // golang.org/x/mod/module's pseudo_test.go.
        let t = 1_517_458_800; // 2018-02-01T04:20:00Z? see utc_stamp below
        assert_eq!(utc_stamp(1_517_458_800), "20180201042000");
        assert_eq!(utc_stamp(0), "19700101000000");
        assert_eq!(utc_stamp(951_782_400), "20000229000000");
        let r = "123456789abc";
        assert_eq!(pseudo_version("", t, r), "v0.0.0-20180201042000-123456789abc");
        assert_eq!(pseudo_version("v1.2.3", t, r), "v1.2.4-0.20180201042000-123456789abc");
        assert_eq!(
            pseudo_version("v1.2.99999999999999999", t, r),
            "v1.2.100000000000000000-0.20180201042000-123456789abc"
        );
        assert_eq!(pseudo_version("v1.2.3-pre", t, r), "v1.2.3-pre.0.20180201042000-123456789abc");
        assert_eq!(pseudo_version("v1.3.0-pre", t, r), "v1.3.0-pre.0.20180201042000-123456789abc");
        for v in [
            "v0.0.0-20180201042000-123456789abc",
            "v1.2.4-0.20180201042000-123456789abc",
            "v1.2.3-pre.0.20180201042000-123456789abc",
            "v1.2.3-pre.0.20180201042000-123456789abc+meta",
        ] {
            assert!(is_pseudo_version(v), "{v}");
        }
        for v in ["v1.2.3", "v1.2.3-pre", "v0.0.0-2018020104200-123456789abc", "v1.2.4-1.20180201042000-123456789abc"] {
            assert!(!is_pseudo_version(v), "{v}");
        }
        assert_eq!(tag_to_version("v1.2.3"), ("v1.2.3".into(), true));
        assert_eq!(tag_to_version("v1.2.3+meta"), ("v1.2.3".into(), false));
        assert_eq!(tag_to_version("v1.2"), (String::new(), false));
        assert_eq!(tag_to_version("v0.0.0-20180201042000-123456789abc"), (String::new(), false));
    }

    #[test]
    fn ldflags_wins() {
        assert_eq!(version_string("v1.2.3", Path::new("/nonexistent")), "rnav v1.2.3");
        assert_eq!(version_string("", Path::new("/")), "rnav (devel, unknown revision)");
    }
}
