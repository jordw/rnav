//! Port of internal/refs/classify_diff_test.go (TestClassify_GoScannerDiff)
//! and the seeds of classify_fuzz_test.go's FuzzClassifyGo: the Go
//! classifier against a Go tokenizer. Every identifier byte must classify
//! Code; every comment, string and char literal byte must not; no range is
//! left open. Go used go/scanner; here a small tokenizer written for this
//! test stands in (it only needs token boundaries, and rejects what
//! go/scanner rejects that matters here: unterminated literals and comments,
//! NUL, invalid UTF-8, a misplaced BOM, illegal characters).
//!
//! Input: Go's own sources under `$GOROOT/src` (or `go env GOROOT`), one
//! file in 25 (Go's -short sampling); RNAV_GOSCAN_ALL=1 checks every file.
//! With no Go tree on disk it prints a skip note and passes: Go sources are
//! input here, never a dependency. See rust/GO-TESTS-index-E.md.
use refs::classify::GO;
use refs::{classified_ranges, Class, Range};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tok {
    Ident,
    Char,
    String,
    Comment,
}

/// The identifier, char, string and comment tokens of a Go file as
/// (start, end, kind), or None where go/scanner would report an error.
fn go_tokens(src: &[u8]) -> Option<Vec<(usize, usize, Tok)>> {
    let text = std::str::from_utf8(src).ok()?;
    if src.contains(&0) {
        return None;
    }
    let bom = "\u{FEFF}";
    let mut i = if text.starts_with(bom) { bom.len() } else { 0 };
    if text[i..].contains(bom) {
        return None;
    }
    let mut out = Vec::new();
    while i < src.len() {
        let c = src[i];
        match c {
            b' ' | b'\t' | b'\n' | b'\r' => i += 1,
            b'/' if src.get(i + 1) == Some(&b'/') => {
                let end = memchr::memchr(b'\n', &src[i..]).map_or(src.len(), |k| i + k);
                out.push((i, end, Tok::Comment));
                i = end;
            }
            b'/' if src.get(i + 1) == Some(&b'*') => {
                let k = memchr::memmem::find(&src[i + 2..], b"*/")?;
                let end = i + 2 + k + 2;
                out.push((i, end, Tok::Comment));
                i = end;
            }
            b'`' => {
                let k = memchr::memchr(b'`', &src[i + 1..])?;
                let end = i + 1 + k + 1;
                out.push((i, end, Tok::String));
                i = end;
            }
            b'"' | b'\'' => {
                let mut j = i + 1;
                loop {
                    match src.get(j) {
                        None | Some(b'\n') => return None,
                        Some(b'\\') => j += 2,
                        Some(&q) if q == c => break,
                        _ => j += 1,
                    }
                }
                let end = j + 1;
                if c == b'\'' && end - i == 2 {
                    return None; // empty rune literal
                }
                out.push((i, end, if c == b'"' { Tok::String } else { Tok::Char }));
                i = end;
            }
            b'0'..=b'9' => {
                i += 1;
                while i < src.len() {
                    let d = src[i];
                    // digits, letters, `_`, `.`, and an exponent's sign
                    let sign = (d == b'+' || d == b'-') && matches!(src[i - 1], b'e' | b'E' | b'p' | b'P');
                    if d.is_ascii_alphanumeric() || d == b'_' || d == b'.' || sign {
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^' | b'<' | b'>' | b'=' | b'!' | b'(' | b')' | b'['
            | b']' | b'{' | b'}' | b',' | b';' | b'.' | b':' | b'~' => i += 1,
            _ => {
                let ch = text[i..].chars().next()?;
                if !(ch == '_' || ch.is_alphabetic()) {
                    return None; // illegal character
                }
                let start = i;
                for ch in text[i..].chars() {
                    if ch == '_' || ch.is_alphanumeric() {
                        i += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                out.push((start, i, Tok::Ident));
            }
        }
    }
    Some(out)
}

fn check_ranges(n: usize, rs: &[Range]) -> Result<(), String> {
    let mut prev = 0;
    for (k, r) in rs.iter().enumerate() {
        if r.end > n || r.start >= r.end {
            return Err(format!("range {k} [{},{}) bad for len {n}", r.start, r.end));
        }
        if r.start < prev {
            return Err(format!("range {k} [{},{}) starts before the previous end {prev}", r.start, r.end));
        }
        prev = r.end;
    }
    Ok(())
}

fn clip(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    if s.chars().count() > 60 {
        s.chars().take(60).collect::<String>() + "…"
    } else {
        s.into_owned()
    }
}

/// goDiff: the classifier against the tokenizer on one Go file; empty for
/// files the tokenizer rejects.
fn go_diff(src: &[u8]) -> Vec<String> {
    let Some(toks) = go_tokens(src) else { return Vec::new() };
    let ranges = classified_ranges(src, &GO);
    if let Err(e) = check_ranges(src.len(), &ranges) {
        return vec![e];
    }
    let line = |off: usize| 1 + src[..off].iter().filter(|&&b| b == b'\n').count();
    let mut msgs = Vec::new();
    for r in &ranges {
        if r.open {
            msgs.push(format!("line {}: {:?} {:?} never closes", line(r.start), r.class, clip(&src[r.start..r.end])));
        }
    }
    let mut classes = vec![Class::Code; src.len()];
    for r in &ranges {
        classes[r.start..r.end].fill(r.class);
    }
    for (off, end, tok) in toks {
        let want = tok == Tok::Ident;
        if let Some(b) = (off..end).find(|&b| (classes[b] == Class::Code) != want) {
            msgs.push(format!(
                "line {}: {tok:?} {:?} byte {} classified {:?}",
                line(off),
                clip(&src[off..end]),
                b - off,
                classes[b]
            ));
        }
        if msgs.len() > 20 {
            break;
        }
    }
    msgs
}

fn big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// goRootSrc: $GOROOT/src, else `go env GOROOT`'s, if on disk.
fn go_root_src() -> Option<PathBuf> {
    let root = std::env::var_os("GOROOT").filter(|r| !r.is_empty()).map(PathBuf::from).or_else(|| {
        let out = std::process::Command::new("go").args(["env", "GOROOT"]).output().ok()?;
        let s = String::from_utf8(out.stdout).ok()?;
        let s = s.trim();
        (out.status.success() && !s.is_empty()).then(|| PathBuf::from(s))
    })?;
    let src = root.join("src");
    src.is_dir().then_some(src)
}

/// filepath.WalkDir order: lexical, directories entered in place, links not
/// followed.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut ents: Vec<_> = rd.flatten().collect();
    ents.sort_by_key(|e| e.file_name());
    for e in ents {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => walk(&p, out),
            Ok(_) if p.extension().is_some_and(|x| x == "go") => out.push(p),
            _ => {}
        }
    }
}

/// TestClassify_GoScannerDiff.
#[test]
fn classify_go_scanner_diff() {
    let Some(root) = go_root_src() else {
        eprintln!("skip: GOROOT/src not found (set GOROOT to check the classifier against Go's sources)");
        return;
    };
    let all = std::env::var_os("RNAV_GOSCAN_ALL").is_some_and(|v| v == "1");
    let mut files = Vec::new();
    walk(&root, &mut files);
    let picked: Vec<PathBuf> =
        files.iter().enumerate().filter(|(k, _)| all || (k + 1) % 25 == 0).map(|(_, p)| p.clone()).collect();
    let (checked, errs) = big_stack(move || {
        let mut checked = 0;
        let mut errs = Vec::new();
        for p in &picked {
            let Ok(src) = std::fs::read(p) else { continue };
            checked += 1;
            let msgs = go_diff(&src);
            if !msgs.is_empty() {
                errs.push(format!("{}:\n  {}", p.display(), msgs.join("\n  ")));
            }
        }
        (checked, errs)
    });
    if checked == 0 {
        eprintln!("skip: no Go files under {}", root.display());
        return;
    }
    eprintln!("checked {checked} of {} files under {}", files.len(), root.display());
    assert!(errs.is_empty(), "{}", errs.join("\n"));
}

/// FuzzClassifyGo's seed corpus (go/parser accepts each).
#[test]
fn fuzz_classify_go_seeds() {
    big_stack(|| {
        for s in [
            "package p\nvar s = `a\\` + \"b\\\"\" + 'c' // x\n",
            "package p\nvar x = '\\'' + y /* z */ + \"/*\" + `//`",
            "package p\nvar a = b / c /* d */ / e\n",
            "package p\nfunc f() { s := \"#\" + `'` + \"`\"; _ = s }\n",
            "package p\nvar r, t = '\"', \"'\" + `\r\n` // \r\n",
            "package p\n/* a\n// b */ type T struct{ F int `json:\"f\"` }\n",
        ] {
            assert!(go_tokens(s.as_bytes()).is_some(), "tokenizer rejects a valid seed: {s:?}");
            let msgs = go_diff(s.as_bytes());
            assert!(msgs.is_empty(), "src {s:?}:\n{}", msgs.join("\n"));
        }
    });
}

/// The tokenizer itself: token boundaries, and what it rejects.
#[test]
fn go_tokenizer_basics() {
    let t = go_tokens(b"x := \"a\\\"b\" + 'c' // d\n/* e */ `f`").unwrap();
    let kinds: Vec<_> = t.iter().map(|&(a, b, k)| (a, b, k)).collect();
    assert_eq!(
        kinds,
        vec![
            (0, 1, Tok::Ident),
            (5, 11, Tok::String),
            (14, 17, Tok::Char),
            (18, 22, Tok::Comment),
            (23, 30, Tok::Comment),
            (31, 34, Tok::String)
        ]
    );
    for bad in [&b"\"open\n"[..], b"/* open", b"`open", b"x @ y", b"a\x00", b"\xff", b"''"] {
        assert!(go_tokens(bad).is_none(), "accepted {:?}", String::from_utf8_lossy(bad));
    }
}
