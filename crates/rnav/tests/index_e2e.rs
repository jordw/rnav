//! The shared index under RNAV_HOME, end to end: an incompatible or corrupt
//! index is rebuilt, and a repo without symbols is built once and then
//! reused. The header is decoded here on its own (the store format: magic,
//! version 4, counts and offsets, flags at 68 with bit 0 = symbol table
//! complete), so a test does not trust the reader it checks.
mod common;
use common::*;
use std::path::Path;

const TRIGRAM_FILE: &str = "trigram.idx";

/// An index file's bytes, damaged.
type Mutation = Box<dyn Fn(Vec<u8>) -> Vec<u8>>;

fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// (num_symbols, symbols complete, first file-table path) of a good v4
/// index, or None.
fn header(dir: &Path) -> Option<(u32, bool, String)> {
    let b = std::fs::read(dir.join(TRIGRAM_FILE)).ok()?;
    if b.len() < 72 || u32le(&b, 8) != 4 {
        return None;
    }
    let fto = u64le(&b, 28) as usize;
    if u32le(&b, 12) == 0 || fto + 2 > b.len() {
        return Some((u32le(&b, 44), u32le(&b, 68) & 1 != 0, String::new()));
    }
    let n = u16::from_le_bytes([b[fto], b[fto + 1]]) as usize;
    let first = String::from_utf8_lossy(b.get(fto + 2..fto + 2 + n)?).into_owned();
    Some((u32le(&b, 44), u32le(&b, 68) & 1 != 0, first))
}

/// TestIndex_IncompatibleOrCorruptIsRebuilt: an index rnav can't trust
/// (another version, bad magic, truncated, scribbled) and garbage in the
/// files beside it are rebuilt or ignored, never misread: every query
/// answers as on a fresh index, and the file is a good index afterwards.
#[test]
fn incompatible_or_corrupt_index_is_rebuilt() {
    let files = go_files(60);
    let r = Repo::git_repo("compat", &refs(&files));
    let queries: [&[&str]; 4] =
        [&["orient", "Func007"], &["orient", "Type042"], &["files", "return 13"], &["refs", "Func021"]];
    let baseline: Vec<String> = queries.iter().map(|q| r.rnav(q).ok().out()).collect();
    let dirs = r.rnav_dirs();
    assert_eq!(dirs.len(), 1, "want one index dir, have {dirs:?}");
    let dir = &dirs[0];
    let idx = dir.join(TRIGRAM_FILE);
    let good = std::fs::read(&idx).unwrap();
    assert!(good.len() >= 200, "index only {} bytes", good.len());
    let magic = good[..8].to_vec();

    let same = |what: &str| {
        for (q, want) in queries.iter().zip(&baseline) {
            let run = r.rnav(q);
            assert!(run.code == 0 && run.out() == *want, "rnav {q:?} with {what}: {run:?}\nwant:\n{want}");
        }
    };
    let garbage = format!("\x00\u{ff} garbage\n../../../etc/passwd\n\n{}\npkg/f007.go\n", "x".repeat(5000));
    for (name, body) in [
        ("trigram.dirty", garbage.as_bytes()),
        ("extractor-version", b"\xff\xfe999".as_slice()),
        (".walk.stamp", b"not a time"),
    ] {
        std::fs::write(dir.join(name), body).unwrap();
        same(&format!("a garbage {name}"));
    }

    let set_version = |v: u32| {
        move |mut b: Vec<u8>| {
            b[8..12].copy_from_slice(&v.to_le_bytes());
            b
        }
    };
    let scribble = |from: usize, to: usize| {
        move |mut b: Vec<u8>| {
            for i in from..to.min(b.len()) {
                b[i] = (i * 7 + 3) as u8;
            }
            b
        }
    };
    let n = good.len();
    let cases: Vec<(&str, Mutation)> = vec![
        ("future version", Box::new(set_version(99))),
        ("ancient version", Box::new(set_version(1))),
        ("older v2 header", Box::new(set_version(2))),
        ("previous v3 format", Box::new(set_version(3))),
        (
            "symbol table not complete",
            Box::new(|mut b: Vec<u8>| {
                b[68..72].copy_from_slice(&0u32.to_le_bytes());
                b
            }),
        ),
        (
            "bad magic",
            Box::new(|mut b: Vec<u8>| {
                b[..8].copy_from_slice(b"NOTRNAV!");
                b
            }),
        ),
        ("empty", Box::new(|_| Vec::new())),
        ("truncated header", Box::new(|b: Vec<u8>| b[..20].to_vec())),
        ("truncated to half", Box::new(|b: Vec<u8>| b[..b.len() / 2].to_vec())),
        ("one byte short", Box::new(|b: Vec<u8>| b[..b.len() - 1].to_vec())),
        ("scribbled header offsets", Box::new(scribble(28, 68))),
        ("scribbled body", Box::new(scribble(n / 3, n / 3 + 64))),
        ("scribbled tail", Box::new(scribble(n - 48, n))),
    ];
    for (name, mutate) in cases {
        std::fs::write(&idx, mutate(good.clone())).unwrap();
        same(&format!("a {name} index"));
        let b = std::fs::read(&idx).unwrap();
        assert_eq!(&b[..8], magic.as_slice(), "{name}: not rebuilt (magic)");
        let (nsym, complete, first) = header(dir).unwrap_or_else(|| panic!("{name}: index not rebuilt (header)"));
        assert!(nsym > 0 && complete, "{name}: index not rebuilt: {nsym} symbols, complete {complete}");
        assert!(first.ends_with(".go") || first.ends_with(".mod"), "{name}: file table starts with {first:?}");
    }
}

struct Snap {
    idx_mod: std::time::SystemTime,
    stamp_mod: std::time::SystemTime,
    idx: Vec<u8>,
}

fn snap(dir: &Path) -> Snap {
    Snap {
        idx_mod: std::fs::metadata(dir.join(TRIGRAM_FILE)).unwrap().modified().unwrap(),
        stamp_mod: std::fs::metadata(dir.join("extractor-version")).unwrap().modified().unwrap(),
        idx: std::fs::read(dir.join(TRIGRAM_FILE)).unwrap(),
    }
}

/// TestIndex_SymbolLessRepoIsBuiltOnceThenReused: a repo with no symbols
/// gets an index like any other: built once, reused (nothing rewritten while
/// nothing changes), ticked not rebuilt on edits, and the tick that brings
/// its first source file indexes that file's symbols.
#[test]
fn symbol_less_repo_is_built_once_then_reused() {
    let r = Repo::git_repo(
        "textonly",
        &[("README.md", "# notes\n\nalpha bravo charlie\n"), ("docs/guide.txt", "delta echo foxtrot\n")],
    );
    assert!(r.rnav(&["files", "bravo"]).stdout.contains("README.md"));
    let dirs = r.rnav_dirs();
    assert_eq!(dirs.len(), 1, "want one index dir, have {dirs:?}");
    let dir = &dirs[0];
    let (nsym, complete, _) = header(dir).expect("a good index after the first build");
    assert!(nsym == 0 && complete, "after the first build: {nsym} symbols, complete {complete}; want 0, complete");
    let built = snap(dir);

    // The first tick after the build may stamp the header in place (same
    // bytes here); no rebuild.
    r.rnav(&["files", "echo"]);
    let settled = snap(dir);
    assert!(
        settled.idx == built.idx && settled.stamp_mod == built.stamp_mod,
        "the command after the build rebuilt the index"
    );
    for q in [&["orient", "Nothing"][..], &["files", "charlie"], &["files", "echo"]] {
        r.rnav(q);
        let now = snap(dir);
        assert!(
            now.idx == settled.idx && now.idx_mod == settled.idx_mod && now.stamp_mod == settled.stamp_mod,
            "rnav {q:?} rewrote the index of an unchanged symbol-less repo"
        );
    }

    r.write("docs/guide.txt", "delta echo golfhotel\n");
    r.git(&["add", "-A"]);
    assert!(r.rnav(&["files", "golfhotel"]).stdout.contains("docs/guide.txt"), "the edit was not found");
    let ticked = snap(dir);
    assert!(ticked.idx != built.idx, "the edit did not reach the index");
    assert_eq!(ticked.stamp_mod, built.stamp_mod, "an edit to a symbol-less repo forced a full rebuild");
    assert!(String::from_utf8_lossy(&ticked.idx).contains("docs/guide.txt"), "index lost its files");
    r.rnav(&["files", "delta"]);
    let now = snap(dir);
    assert!(now.idx == ticked.idx && now.stamp_mod == ticked.stamp_mod, "rewritten again after the tick");

    r.write("pkg/a.go", "package pkg\n\nfunc FirstSymbol() {}\n");
    r.git(&["add", "-A"]);
    let run = r.rnav(&["orient", "FirstSymbol"]);
    assert!(run.stdout.contains("pkg/a.go"), "orient FirstSymbol: {}", run.out());
    assert_eq!(snap(dir).stamp_mod, built.stamp_mod, "adding the first source file forced a full rebuild");
    let (nsym, complete, _) = header(dir).unwrap();
    assert!(nsym == 1 && complete, "after the first source file: {nsym} symbols, complete {complete}");
}
