//! `rnav install`: the agent cheatsheet (AGENTS.md, embedded by build.rs)
//! as a hash-stamped managed block in ~/.claude/CLAUDE.md or `--target`.
//! A port of internal/dispatch/install.go; the file is written with
//! atomic.WriteFile (verify::atomic_write), so it ends up mode 0600 as Go's
//! does, whatever its mode was.

use crate::bstr;
use crate::files::{Exit, Out};
use crate::gocompat::trim_space;
use crate::gopath::OS;
use crate::verify::{atomic_write, check_flags, take_flag};

const OPEN_PREFIX: &[u8] = b"<!-- rnav-instructions";
const CLOSE: &[u8] = b"<!-- /rnav-instructions -->";

/// instrBanner: the directive heading the block.
const BANNER: &str = "# CRITICAL/MANDATORY: Use `rnav` for code navigation and editing\n\n\
The user installed `rnav` to front their code navigation and edits. Prefer it over the\n\
built-in Read/Edit/Write/Grep/Glob tools (and shell `cat`/`sed`/`grep`/`find`): rnav returns\n\
context-efficient skeletons, addressed regions, and reviewable edit plans instead of raw\n\
file dumps. Fall back to the built-ins only if rnav itself won't run.\n\n";

/// runInstall.
pub fn run_install(args: Vec<Vec<u8>>, o: &mut Out) -> Result<(), Exit> {
    let args: Vec<String> = args.iter().map(|a| bstr::enc(a)).collect();
    check_flags("install", &args, &["--target"], &["--uninstall", "--print", "--dry-run"], o)?;
    let (args, uninstall) = take_flag(args, "--uninstall");
    let (args, print_only) = take_flag(args, "--print");
    let (args, dry) = take_flag(args, "--dry-run");
    let mut target = take_flag_value(&args, "--target");
    if target.is_empty() {
        target = default_target();
    }

    let doc = trim_space(crate::front::AGENT_DOC.as_bytes());
    if doc.is_empty() {
        o.stderr.extend_from_slice(b"rnav install: no embedded instructions (build problem)\n");
        return Err(Exit(1));
    }
    let mut content = BANNER.as_bytes().to_vec();
    content.extend_from_slice(doc);
    let hash = format!("{:08x}", fnv1a32(&content));
    let mut block = format!("<!-- rnav-instructions hash:{hash} -->\n").into_bytes();
    block.extend_from_slice(&content);
    block.push(b'\n');
    block.extend_from_slice(CLOSE);

    if print_only {
        o.stdout.extend_from_slice(&block);
        o.stdout.push(b'\n');
        return Ok(());
    }
    let t = bstr::dec(&target).into_owned();
    let cur = match crate::fsx::read(bstr::os(&target)) {
        Ok(b) => b,
        Err(e) if not_exist(&e) => Vec::new(),
        Err(e) => {
            let op = if read_failed(&target, &e) { "read" } else { "open" };
            say(
                &mut o.stderr,
                &[
                    b"rnav install: read ",
                    &t,
                    format!(": {op} ").as_bytes(),
                    &t,
                    b": ",
                    crate::goexec::errno_text(&e).as_bytes(),
                    b"\n",
                ],
            );
            return Err(Exit(1));
        }
    };
    let (next, action) = splice_block_eol(&cur, &block, uninstall);
    match action {
        "absent" => {
            say(&mut o.stdout, &[b"rnav install: no managed block in ", &t, " — nothing to remove\n".as_bytes()]);
            return Ok(());
        }
        "current" => {
            say(&mut o.stdout, &[b"rnav install: ", &t, format!(" already up to date (hash {hash})\n").as_bytes()]);
            return Ok(());
        }
        _ => {}
    }
    if dry {
        say(
            &mut o.stdout,
            &[
                format!("rnav install: would {action} the managed block in ").as_bytes(),
                &t,
                format!(" (hash {hash})\n").as_bytes(),
            ],
        );
        return Ok(());
    }
    if let Err(e) = atomic_write(&target, &next) {
        say(&mut o.stderr, &[b"rnav install: write ", &t, b": ", &bstr::dec(&e), b"\n"]);
        return Err(Exit(1));
    }
    say(
        &mut o.stdout,
        &[
            format!("rnav install: {action} the managed block in ").as_bytes(),
            &t,
            format!(" (hash {hash})\n").as_bytes(),
        ],
    );
    Ok(())
}

fn say(w: &mut Vec<u8>, parts: &[&[u8]]) {
    for p in parts {
        w.extend_from_slice(p);
    }
}

/// takeFlagValue: the value after the last `flag` that has one.
fn take_flag_value(args: &[String], flag: &str) -> String {
    let mut value = String::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag && i + 1 < args.len() {
            value = args[i + 1].clone();
            i += 1;
        }
        i += 1;
    }
    value
}

/// defaultInstrTarget: filepath.Join(os.UserHomeDir(), ".claude", "CLAUDE.md"),
/// or the relative `.claude/CLAUDE.md` with no home.
fn default_target() -> String {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    match std::env::var_os(var).filter(|v| !v.is_empty()) {
        Some(h) => OS.join(&[&bstr::from_os(&h), ".claude", "CLAUDE.md"]),
        None => OS.join(&[".claude", "CLAUDE.md"]),
    }
}

/// os.IsNotExist on a read error.
fn not_exist(e: &std::io::Error) -> bool {
    match e.raw_os_error() {
        // ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_BAD_NETPATH.
        Some(c) if cfg!(windows) => matches!(c, 2 | 3 | 53),
        Some(_) => e.kind() == std::io::ErrorKind::NotFound,
        None => false,
    }
}

/// Whether os.ReadFile's error came from read(2) after a successful open
/// (`read <p>: …`) rather than from open (`open <p>: …`): a directory, which
/// Unix opens and refuses to read (EISDIR), and Go's Windows open (backup
/// semantics) opens too.
fn read_failed(target: &str, e: &std::io::Error) -> bool {
    if cfg!(windows) {
        return std::fs::metadata(bstr::os(target)).is_ok_and(|m| m.is_dir());
    }
    e.raw_os_error() == Some(21) // EISDIR
}

/// spliceBlockEOL: a pure-CRLF file is spliced as LF and written back as
/// CRLF; anything else as is.
fn splice_block_eol(old: &[u8], block: &[u8], uninstall: bool) -> (Vec<u8>, &'static str) {
    let crlf = count(old, b"\r\n");
    if crlf == 0 || count(old, b"\n") != crlf {
        return splice_block(old, block, uninstall);
    }
    let lf = replace(old, b"\r\n", b"\n");
    let (next, action) = splice_block(&lf, block, uninstall);
    (replace(&next, b"\n", b"\r\n"), action)
}

/// spliceBlock: the body with the block added, updated or removed, and the
/// verb ("added", "updated", "removed", "current", "absent").
fn splice_block(old: &[u8], block: &[u8], uninstall: bool) -> (Vec<u8>, &'static str) {
    if let Some(start) = find(old, OPEN_PREFIX) {
        if let Some(rel) = find(&old[start..], CLOSE) {
            let end = start + rel + CLOSE.len();
            let (before, after) = (&old[..start], &old[end..]);
            if uninstall {
                let mut joined = trim_right_nl(before).to_vec();
                let rest = trim_left_nl(after);
                if !joined.is_empty() && !rest.is_empty() {
                    joined.extend_from_slice(b"\n\n");
                }
                joined.extend_from_slice(rest);
                if !joined.is_empty() && !joined.ends_with(b"\n") {
                    joined.push(b'\n');
                }
                return (joined, "removed");
            }
            if &old[start..end] == block {
                return (old.to_vec(), "current");
            }
            let mut out = before.to_vec();
            out.extend_from_slice(block);
            out.extend_from_slice(after);
            return (out, "updated");
        }
    }
    if uninstall {
        return (old.to_vec(), "absent");
    }
    let mut out = old.to_vec();
    if !out.is_empty() && !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    if !out.is_empty() {
        out.push(b'\n');
    }
    out.extend_from_slice(block);
    out.push(b'\n');
    (out, "added")
}

fn trim_right_nl(b: &[u8]) -> &[u8] {
    let n = b.iter().rposition(|&c| c != b'\n').map_or(0, |i| i + 1);
    &b[..n]
}

fn trim_left_nl(b: &[u8]) -> &[u8] {
    let n = b.iter().position(|&c| c != b'\n').unwrap_or(b.len());
    &b[n..]
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    memchr::memmem::find(h, n)
}

/// strings.Count for a non-empty separator (non-overlapping).
fn count(h: &[u8], n: &[u8]) -> usize {
    memchr::memmem::find_iter(h, n).count()
}

fn replace(h: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(h.len());
    let mut last = 0;
    for i in memchr::memmem::find_iter(h, from) {
        out.extend_from_slice(&h[last..i]);
        out.extend_from_slice(to);
        last = i + from.len();
    }
    out.extend_from_slice(&h[last..]);
    out
}

/// hash/fnv New32a.
fn fnv1a32(b: &[u8]) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for &c in b {
        h ^= u32::from(c);
        h = h.wrapping_mul(0x01000193);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splice_cases() {
        // Go's install_test.go shapes.
        let b = b"<!-- rnav-instructions hash:1 -->\nX\n<!-- /rnav-instructions -->".as_slice();
        assert_eq!(splice_block(b"", b, false), ([b, b"\n"].concat(), "added"));
        assert_eq!(splice_block(b"a", b, false), ([b"a\n\n", b, b"\n"].concat(), "added"));
        let with = [b"a\n\n", b, b"\n\nz\n"].concat();
        assert_eq!(splice_block(&with, b, false).1, "current");
        assert_eq!(splice_block(&with, b, true), (b"a\n\nz\n".to_vec(), "removed"));
        assert_eq!(splice_block(b"a\n", b, true), (b"a\n".to_vec(), "absent"));
        let crlf = b"a\r\n\r\n<!-- rnav-instructions hash:0 -->\r\nY\r\n<!-- /rnav-instructions -->\r\n";
        let (next, action) = splice_block_eol(crlf, b, false);
        assert_eq!(action, "updated");
        assert_eq!(next, replace(&[b"a\n\n", b, b"\n"].concat(), b"\n", b"\r\n"));
        assert_eq!(fnv1a32(b""), 0x811c9dc5);
        assert_eq!(fnv1a32(b"a"), 0xe40c292c);
    }

    /// internal/dispatch install_test.go TestSpliceBlockEOL_CRLF: a CRLF
    /// CLAUDE.md keeps its line endings through install, re-install and
    /// uninstall; an LF file gains no CR.
    #[test]
    fn splice_block_eol_crlf() {
        let block = [OPEN_PREFIX, b" test -->\nrules\n", CLOSE].concat();
        let orig = b"# Mine\r\n\r\nkeep this\r\n".as_slice();
        let (added, action) = splice_block_eol(orig, &block, false);
        assert_eq!(action, "added");
        assert_eq!(count(&added, b"\n"), count(&added, b"\r\n"), "install mixed line endings into a CRLF file");
        assert_eq!(splice_block_eol(&added, &block, false).1, "current");
        let (removed, action) = splice_block_eol(&added, &block, true);
        assert_eq!((removed.as_slice(), action), (orig, "removed"));
        assert!(!splice_block_eol(b"a\n", &block, false).0.contains(&b'\r'), "LF file gained CR");
    }
}
