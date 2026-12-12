//! The edit transaction's tests: file reads, line endings, commits, the
//! file lock, the splice, and the splice's properties as fixed-seed loops.
use super::*;
use std::fs;

/// A scratch directory, removed on drop.
pub(crate) struct Scratch(pub String);

impl Scratch {
    pub fn new(tag: &str) -> Scratch {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("rnav-txn-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let d = fs::canonicalize(&d).unwrap();
        Scratch(d.to_str().unwrap().to_string())
    }
    pub fn file(&self, name: &str, body: &[u8]) -> String {
        let p = OS.join(&[&self.0, name]);
        fs::write(&p, body).unwrap();
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(p: &str) -> String {
    String::from_utf8(fs::read(p).unwrap()).unwrap()
}

fn tmp_file(content: &str) -> (Scratch, String) {
    let s = Scratch::new("f");
    let p = s.file("test.go", content.as_bytes());
    (s, p)
}

// ------------------------------------------------------------ reads

#[test]
fn file_hash_is_sha256_prefix() {
    let (_s, p) = tmp_file("hello world");
    let h = hash_bytes(&fs::read(&p).unwrap());
    let want = hex(&Sha256::digest(b"hello world"))[..16].to_string();
    assert_eq!(h, want);
    assert_eq!(h.len(), 16);
    assert!(h.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)));
    assert_ne!(hash_bytes(b"input one"), hash_bytes(b"input two"));
    assert!(read_file("/nonexistent/file.go").is_err());
}

// ------------------------------------------------------------- line endings

#[test]
fn line_ending_cases() {
    for (data, want) in [
        ("", ""),
        ("one line", ""),
        ("a\nb\n", "\n"),
        ("a\r\nb\r\n", "\r\n"),
        ("a\r\nb\r\nc\n", "\r\n"),
        ("a\r\nb\nc\n", "\n"),
    ] {
        assert_eq!(line_ending(data.as_bytes()), want.as_bytes(), "{data:?}");
    }
}

#[test]
fn with_line_ending_cases() {
    for (text, eol, want) in [
        ("a\nb\n", "\r\n", "a\r\nb\r\n"),
        ("a\r\nb\n", "\r\n", "a\r\nb\r\n"),
        ("a\r\nb\r\n", "\n", "a\nb\n"),
        ("a\nb", "", "a\nb"),
        ("x\ry", "\r\n", "x\ry"),
    ] {
        assert_eq!(with_line_ending(text.as_bytes(), eol.as_bytes()), want.as_bytes(), "{text:?} {eol:?}");
    }
}

#[test]
fn crlf_file_keeps_crlf() {
    let s = Scratch::new("crlf");
    let orig = "package a\r\n\r\nfunc F() {\r\n}\r\n";
    let crlf = s.file("a.go", orig.as_bytes());
    let lf = s.file("b.go", b"package b\n");
    let mut tx = Transaction::new();
    let end = orig.len() as u32;
    tx.add(&crlf, end, end, b"\nfunc G() {\n\treturn\n}\n", "");
    tx.add(&lf, 10, 10, b"\r\nfunc H() {}\r\n", "");
    tx.commit().unwrap();
    assert_eq!(read(&crlf), format!("{orig}\r\nfunc G() {{\r\n\treturn\r\n}}\r\n"));
    assert_eq!(read(&lf), "package b\n\nfunc H() {}\n");
}

#[test]
fn add_delete_closes_crlf_gap() {
    for eol in ["\n", "\r\n"] {
        let s = Scratch::new("gap");
        let src = "a\nb\n\n\nc\n".replace('\n', eol);
        let p = s.file("f.txt", src.as_bytes());
        let start = ("a".len() + eol.len()) as u32;
        let end = start + ("b".len() + eol.len()) as u32;
        let mut tx = Transaction::new();
        tx.add_delete(&p, start, end, "");
        tx.commit().unwrap();
        assert_eq!(read(&p), "a\nc\n".replace('\n', eol), "eol {eol:?}");
    }
}

// ----------------------------------------------------- transactions

#[test]
fn single_and_multiple_edits() {
    let (_s, p) = tmp_file("aaabbbccc");
    let mut tx = Transaction::new();
    tx.add(&p, 3, 6, b"XXX", "");
    tx.commit().unwrap();
    assert_eq!(read(&p), "aaaXXXccc");

    let (_s, p) = tmp_file("aaa bbb ccc");
    let mut tx = Transaction::new();
    tx.add(&p, 0, 3, b"AAA", "");
    tx.add(&p, 8, 11, b"CCC", "");
    tx.commit().unwrap();
    assert_eq!(read(&p), "AAA bbb CCC");

    let s = Scratch::new("multi");
    let (p1, p2) = (s.file("a.txt", b"hello"), s.file("b.txt", b"world"));
    let mut tx = Transaction::new();
    tx.add(&p1, 0, 5, b"HELLO", "");
    tx.add(&p2, 0, 5, b"WORLD", "");
    tx.commit().unwrap();
    assert_eq!((read(&p1), read(&p2)), ("HELLO".into(), "WORLD".into()));
}

#[test]
fn hash_check_on_first_edit() {
    let (_s, p) = tmp_file("abcdef");
    let mut tx = Transaction::new();
    tx.add(&p, 0, 3, b"XXX", "deadbeef");
    assert!(tx.commit().is_err());
    assert_eq!(read(&p), "abcdef");
}

#[test]
fn mid_line_delete_keeps_newline() {
    let src = "x := 1 // TODO\n\ty := 2\n";
    let (_s, p) = tmp_file(src);
    let start = "x := 1".len() as u32;
    let mut tx = Transaction::new();
    tx.add(&p, start, start + " // TODO".len() as u32, b"", "");
    tx.commit().unwrap();
    assert_eq!(read(&p), "x := 1\n\ty := 2\n");
}

#[test]
fn add_delete_closes_gap() {
    let src = "a\nb\n\n\nc\n";
    let (_s, exact) = tmp_file(src);
    let mut tx = Transaction::new();
    tx.add(&exact, 2, 4, b"", "");
    tx.commit().unwrap();
    assert_eq!(read(&exact), "a\n\n\nc\n", "Add");

    let (_s2, gap) = tmp_file(src);
    let mut tx = Transaction::new();
    tx.add_delete(&gap, 2, 4, "");
    tx.commit().unwrap();
    assert_eq!(read(&gap), "a\nc\n", "AddDelete");

    let (_s3, mid) = tmp_file("ab\ncd\n");
    let mut tx = Transaction::new();
    tx.add_delete(&mid, 1, 2, "");
    tx.commit().unwrap();
    assert_eq!(read(&mid), "a\ncd\n", "AddDelete mid-line");
}

#[test]
fn close_gap_keeps_next_edit() {
    for (src, ins, want) in [
        ("a\n\nb\n", "\n", "\n\nb\n"),
        ("a\r\n\r\nb\r\n", "\r\n", "\r\n\r\nb\r\n"),
        ("a\n\nb\n", "new\n", "new\n\nb\n"),
    ] {
        let (_s, p) = tmp_file(src);
        let nl = (src.find('\n').unwrap() + 1) as u32;
        let mut tx = Transaction::new();
        tx.add_delete(&p, 0, nl, "");
        tx.add(&p, nl, nl, ins.as_bytes(), "");
        tx.commit().unwrap();
        assert_eq!(read(&p), want, "{src:?}");
    }
}

#[cfg(unix)]
#[test]
fn symlink_edits_target() {
    let (s, target) = tmp_file("hello");
    let link = OS.join(&[&s.0, "link"]);
    std::os::unix::fs::symlink("test.go", &link).unwrap();
    let mut tx = Transaction::new();
    tx.add(&link, 0, 5, b"HELLO", "");
    tx.commit().unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "link is no longer a symlink");
    assert_eq!(read(&target), "HELLO");
}

#[test]
fn rejects_overlap() {
    for (name, a, b, reject) in [
        ("crossing", (0, 4), (2, 6), true),
        ("nested", (0, 8), (2, 3), true),
        ("same span", (2, 4), (2, 4), true),
        ("insert inside a span", (0, 4), (2, 2), true),
        ("insert at a span's start", (2, 4), (2, 2), true),
        ("adjacent", (0, 2), (2, 4), false),
        ("insert at a span's end", (0, 2), (2, 2), false),
        ("two inserts at one offset", (3, 3), (3, 3), false),
    ] {
        let s = Scratch::new("overlap");
        let other = s.file("other.txt", b"untouched");
        let f = s.file("f.txt", b"abcdefghij");
        let mut tx = Transaction::new();
        tx.add(&other, 0, 9, b"changed", "");
        tx.add(&f, a.0, a.1, b"X", "");
        tx.add(&f, b.0, b.1, b"Y", "");
        let r = tx.commit();
        if reject {
            assert!(r.as_ref().is_err_and(|e| e.contains("overlapping edits")), "{name}: {r:?}");
            assert_eq!(read(&other), "untouched", "{name}");
            assert_eq!(read(&f), "abcdefghij", "{name}");
        } else {
            assert!(r.is_ok(), "{name}: {r:?}");
        }
    }
}

#[test]
fn create_failure_rolls_back_edits_and_new_files() {
    let s = Scratch::new("mixed");
    let existing = s.file("old", b"before");
    let first = OS.join(&[&s.0, "first"]);
    let blocked = OS.join(&[&first, "child"]);
    let mut tx = Transaction::new();
    tx.add(&existing, 0, 6, b"after", &hash_bytes(b"before"));
    let result = tx.commit_with_creates(&[(first.clone(), b"new".to_vec()), (blocked, vec![])]);
    assert!(result.is_err());
    assert_eq!(read(&existing), "before");
    assert!(fs::symlink_metadata(&first).is_err());
}

#[test]
fn restore_backups_tries_every_file() {
    let s = Scratch::new("restore");
    let good = s.file("good.txt", b"new");
    let good_bak = s.file(".rnav-backup-good", b"orig");
    let bad_bak = s.file(".rnav-backup-bad", b"orig-bad");
    let bad = OS.join(&[&s.0, "missing-dir", "bad.txt"]);
    let gone = s.file("gone.txt", b"new");
    let changed = s.file("changed.txt", b"external");
    let changed_bak = s.file(".rnav-backup-changed", b"original");
    let alias = OS.join(&[&s.0, "alias"]);
    fs::hard_link(&good, &alias).unwrap();
    let cause = "invalid argument".to_string();
    let err = restore_backups(
        cause.clone(),
        &[
            Written { file: bad.clone(), backup: bad_bak.clone(), written_hash: hash_bytes(b"new"), mode: 0o644 },
            Written { file: good.clone(), backup: good_bak.clone(), written_hash: hash_bytes(b"new"), mode: 0o644 },
            Written {
                file: changed.clone(),
                backup: changed_bak.clone(),
                written_hash: hash_bytes(b"new"),
                mode: 0o644,
            },
            Written {
                file: gone.clone(),
                backup: OS.join(&[&s.0, "no-backup"]),
                written_hash: hash_bytes(b"new"),
                mode: 0o644,
            },
        ],
    );
    assert!(err.starts_with(&cause), "err = {err}, want it to wrap the cause");
    assert_eq!(read(&alias), "new", "rollback must replace the destination without truncating its inode");
    assert_eq!(read(&changed), "external");
    assert_eq!(read(&changed_bak), "original");
    for want in [format!("restore {bad}"), format!("kept in {bad_bak}"), format!("restore {gone}")] {
        assert!(err.contains(&want), "err missing {want:?}: {err}");
    }
    assert_eq!(read(&good), "orig", "good file restored after the earlier failure");
    assert!(fs::metadata(&good_bak).is_err(), "restored file's backup not removed");
    assert!(fs::metadata(&bad_bak).is_ok(), "failed restore's backup was removed");
    assert_eq!(restore_backups(cause.clone(), &[]), cause);
}

// ------------------------------------------------- file lock (Unix)

#[cfg(unix)]
#[test]
fn read_locked_holds_commit_lock() {
    use std::os::unix::io::AsRawFd;
    let s = Scratch::new("lock");
    let target = s.file("t.go", b"package t\n");
    let link = OS.join(&[&s.0, "l.go"]);
    std::os::unix::fs::symlink("t.go", &link).unwrap();
    let real = pathrules::eval_symlinks(&target).unwrap();
    let mut key = real;
    if cfg!(target_os = "macos") {
        key = key.to_lowercase();
    }
    let lock_path = OS.join(&[
        &temp_dir(),
        &format!("rnav-locks-{}", uid()),
        &format!("{}.lock", hex(&Sha256::digest(key.as_bytes())[..12])),
    ]);
    let mut held = false;
    let data = read_locked(&link, |p| {
        let lf = fs::OpenOptions::new().read(true).write(true).open(&lock_path).expect("lock file");
        // LOCK_EX|LOCK_NB fails with EWOULDBLOCK while the lock is held.
        let r = unsafe { libc::flock(lf.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        held = r != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EWOULDBLOCK);
        fs::read(p).unwrap()
    });
    assert_eq!(data, b"package t\n");
    assert!(held, "the read ran without the commit lock on the file's real path");
}

// ------------------------------------------------------- splice

#[derive(Clone, Debug)]
struct Pend {
    start: u32,
    end: u32,
    repl: Vec<u8>,
    close_gap: bool,
}

/// The plain loop the generated splice replaced (reverse, stable sort by
/// descending start, a closing deletion's gap stopping at the next edit),
/// kept to check the generated splice against.
fn splice_legacy(file: &str, data: &[u8], edits: &[Pend]) -> Result<Vec<u8>, String> {
    let mut edits: Vec<Pend> = edits.to_vec();
    edits.reverse();
    edits.sort_by_key(|e| std::cmp::Reverse(e.start)); // stable
    for i in 0..edits.len() {
        let e = &edits[i];
        if e.start as usize > data.len() || e.end as usize > data.len() || e.start > e.end {
            return Err(format!(
                "transaction: span [{}:{}] out of range for {file} (len {})",
                e.start,
                e.end,
                data.len()
            ));
        }
        if i == 0 {
            continue;
        }
        let next = &edits[i - 1];
        if e.end > next.start || (e.start == next.start && (e.end > e.start || next.end > next.start)) {
            return Err(format!(
                "transaction: overlapping edits in {file}: [{}:{}] and [{}:{}]; nothing written",
                e.start, e.end, next.start, next.end
            ));
        }
    }
    let mut data = data.to_vec();
    for (i, e) in edits.iter().enumerate() {
        let (sb, mut eb) = (e.start as usize, e.end as usize);
        let limit = if i > 0 { edits[i - 1].start as usize } else { data.len() };
        let whole = (sb == 0 || data[sb - 1] == b'\n') && eb > sb && data[eb - 1] == b'\n';
        if e.close_gap && e.repl.is_empty() && whole {
            loop {
                if eb < limit && data[eb] == b'\n' {
                    eb += 1;
                } else if eb + 1 < limit && data[eb] == b'\r' && data[eb + 1] == b'\n' {
                    eb += 2;
                } else {
                    break;
                }
            }
        }
        data.splice(sb..eb, e.repl.iter().copied());
    }
    Ok(data)
}

/// A fixed-seed generator (xorshift): it covers the corners counted below.
pub(crate) struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }
    pub fn n(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// A random file and edit list.
fn random_case(r: &mut Rng) -> (Vec<u8>, Vec<Pend>) {
    let alpha: &[u8] = if r.n(2) == 0 { b"ab\n\n\n" } else { b"a\r\n\n\r\n\r" };
    let data: Vec<u8> = (0..r.n(40)).map(|_| alpha[r.n(alpha.len())]).collect();
    let mut n = r.n(8);
    if r.n(10) == 0 {
        n = 13 + r.n(10);
    }
    let mut edits: Vec<Pend> = Vec::with_capacity(n);
    for i in 0..n {
        let mut a = r.n(data.len() + 2);
        if i > 0 && r.n(3) == 0 {
            a = edits[i - 1].end as usize;
            let mut k = r.n(4);
            while k > 0 && a < data.len() && (data[a] == b'\n' || data[a] == b'\r') {
                a += 1;
                k -= 1;
            }
        }
        let mut b = a + r.n(6);
        let mut line_drop = false;
        if r.n(3) == 0 {
            b = a;
        } else if r.n(3) == 0 && a <= data.len() {
            line_drop = r.n(4) != 0;
            while a > 0 && data[a - 1] != b'\n' {
                a -= 1;
            }
            b = a + 1 + r.n(4);
            while b < data.len() && data[b - 1] != b'\n' {
                b += 1;
            }
        }
        let pieces: [&[u8]; 13] =
            [b"", b"", b"", b"x", b"\n", b"\n\ny", b"z\n", b"\r", b"\r\n", b"\n\r", b"\r\n\r", b"y\r", b"\r\n\r\ny"];
        let repl = pieces[r.n(13)].to_vec();
        let mut e = Pend { start: a as u32, end: b as u32, repl, close_gap: r.n(2) == 0 };
        if line_drop {
            e.repl.clear();
            e.close_gap = true;
        }
        edits.push(e);
    }
    (data, edits)
}

/// corners: a closing deletion whose blank lines run into the next edit's
/// start, and two different insertions at one offset.
fn corners(data: &[u8], edits: &[Pend]) -> (usize, usize) {
    let (mut stopped, mut ordered) = (0, 0);
    for (i, e) in edits.iter().enumerate() {
        for (j, f) in edits.iter().enumerate() {
            if i == j {
                continue;
            }
            if e.start == f.start && i < j && e.repl != f.repl {
                ordered = 1;
            }
            let (sb, eb, fs) = (e.start as usize, e.end as usize, f.start as usize);
            if e.close_gap
                && e.repl.is_empty()
                && eb > sb
                && (sb == 0 || data[sb - 1] == b'\n')
                && data[eb - 1] == b'\n'
                && fs >= eb
                && fs < data.len()
                && data[fs] == b'\n'
                && data[eb..fs].iter().all(|&c| c == b'\n' || c == b'\r')
            {
                stopped = 1;
            }
        }
    }
    (stopped, ordered)
}

/// The generated splice (what a transaction's commit runs) against the plain
/// loop on random inputs: the same bytes or the same error.
#[test]
fn splice_matches_legacy_loop() {
    let mut r = Rng(1);
    let (mut ok, mut refused, mut stopped, mut ordered) = (0, 0, 0, 0);
    for _ in 0..200000 {
        let (data, edits) = random_case(&mut r);
        let want = splice_legacy("f", &data, &edits);
        let tuples: Vec<(u32, u32, Vec<u8>, bool)> =
            edits.iter().map(|e| (e.start, e.end, e.repl.clone(), e.close_gap)).collect();
        let got = splice_file("f", data.clone(), &tuples);
        assert_eq!(got, want, "data {:?} edits {edits:?}", String::from_utf8_lossy(&data));
        if want.is_ok() {
            ok += 1;
            let (s, o) = corners(&data, &edits);
            stopped += s;
            ordered += o;
        } else {
            refused += 1;
        }
    }
    assert!(ok >= 20000 && refused >= 20000, "unbalanced cases: {ok} applied, {refused} refused");
    assert!(stopped >= 2000 && ordered >= 2000, "too few corners: {stopped} stopped, {ordered} ordered");
}

// ----------------------------------------- splice properties

#[derive(Clone, Debug)]
struct FHunk {
    start: usize,
    end: usize,
    repl: Vec<u8>,
    order: usize,
}

/// Hunks from a plan: four plan bytes per hunk (start, length, replacement, kind).
fn fuzz_hunks(plan: &[u8], n: usize) -> Vec<FHunk> {
    let pieces: [&str; 8] = ["", "x", "YY", "\n", "z\n", "\r\n", "q\r\nr", "é"];
    let mut hs = Vec::new();
    let mut i = 0;
    while i + 4 <= plan.len() && hs.len() < 16 {
        let start = plan[i] as usize % (n + 1);
        let mut length = plan[i + 1] as usize % (n - start + 1);
        if plan[i + 3].is_multiple_of(3) {
            length = 0;
        }
        let repl =
            [pieces[(plan[i + 2] % 8) as usize], pieces[((plan[i + 2] >> 3) % 8) as usize]].concat().into_bytes();
        hs.push(FHunk { start, end: start + length, repl, order: hs.len() });
        i += 4;
    }
    hs
}

fn overlaps(a: &FHunk, b: &FHunk) -> bool {
    if a.start < b.end && b.start < a.end {
        return true;
    }
    a.start == b.start && (a.end > a.start || b.end > b.start)
}

/// The splice's model: non-overlapping hunks front to back, insertions at one offset
/// in Add order (before a span starting there), each replacement taking eol.
fn splice_model(data: &[u8], hs: &[FHunk], eol: &[u8]) -> Vec<u8> {
    let mut sorted = hs.to_vec();
    sorted.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then_with(|| (a.end > a.start).cmp(&(b.end > b.start)))
            .then_with(|| a.order.cmp(&b.order))
    });
    let mut out = Vec::new();
    let mut at = 0;
    for h in &sorted {
        out.extend_from_slice(&data[at..h.start]);
        out.extend_from_slice(&with_line_ending(&h.repl, eol));
        at = h.end;
    }
    out.extend_from_slice(&data[at..]);
    out
}

/// One (data, plan) input of the splice property checks.
fn fuzz_splice_one(data: &[u8], plan: &[u8]) {
    let data = &data[..data.len().min(2048)];
    let hs = fuzz_hunks(plan, data.len());
    if hs.is_empty() {
        return;
    }
    let conflict = (0..hs.len()).any(|i| (i + 1..hs.len()).any(|j| overlaps(&hs[i], &hs[j])));
    let s = Scratch::new("fz");
    let path = s.file("f.txt", data);
    let mut tx = Transaction::new();
    let h = hash_bytes(data);
    for x in &hs {
        tx.add(&path, x.start as u32, x.end as u32, &x.repl, &h);
    }
    let r = tx.commit();
    let got = fs::read(&path).unwrap();
    let ctx = || format!("hunks {hs:?} on {:?}", String::from_utf8_lossy(data));
    if conflict {
        assert!(r.as_ref().is_err_and(|e| e.contains("overlapping")), "{}: {r:?}, want a refusal", ctx());
        assert_eq!(got, data, "{}: refused commit changed the file", ctx());
        return;
    }
    assert!(r.is_ok(), "{}: {r:?}", ctx());
    assert_eq!(
        String::from_utf8_lossy(&got),
        String::from_utf8_lossy(&splice_model(data, &hs, line_ending(data))),
        "{}",
        ctx()
    );
    assert_eq!(fs::read_dir(&s.0).unwrap().count(), 1, "{}: leftover files after commit", ctx());
    if hs.iter().any(|x| x.repl.contains(&b'\r') || x.repl.contains(&b'\n')) {
        return;
    }
    let seq = s.file("seq.txt", data);
    let mut order = hs.clone();
    order.sort_by(|a, b| {
        b.start
            .cmp(&a.start)
            .then_with(|| (b.end > b.start).cmp(&(a.end > a.start)))
            .then_with(|| b.order.cmp(&a.order))
    });
    for x in &order {
        let mut one = Transaction::new();
        one.add(&seq, x.start as u32, x.end as u32, &x.repl, "");
        one.commit().unwrap_or_else(|e| panic!("single hunk {x:?}: {e}"));
    }
    assert_eq!(fs::read(&seq).unwrap(), got, "{}: one transaction vs one at a time", ctx());
}

#[test]
fn fuzz_transaction_splice() {
    let seeds: [(&[u8], &[u8]); 7] = [
        (b"aaa bbb ccc", &[0, 3, 1, 1, 8, 3, 2, 1]),
        (b"abcdefghij", &[3, 0, 1, 0, 3, 0, 2, 0, 3, 0, 3, 0]),
        (b"abcdefghij", &[0, 4, 1, 1, 2, 4, 2, 1]),
        (b"abcdefghij", &[2, 2, 1, 1, 2, 0, 2, 0]),
        (b"one\r\ntwo\r\nthree\r\n", &[5, 3, 4, 1, 0, 0, 3, 0]),
        (b"one\ntwo\n", &[4, 4, 5, 1, 8, 0, 4, 0]),
        (b"", &[0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0]),
    ];
    for (d, p) in seeds {
        fuzz_splice_one(d, p);
    }
    let mut r = Rng(7);
    let alpha: &[u8] = b"ab \n\r\nxy";
    for _ in 0..1500 {
        let (d, _) = seeds[r.n(seeds.len())];
        let mut data = d.to_vec();
        for _ in 0..r.n(6) {
            let at = r.n(data.len() + 1);
            data.insert(at, alpha[r.n(alpha.len())]);
        }
        let plan: Vec<u8> = (0..4 * (1 + r.n(6))).map(|_| r.next() as u8).collect();
        fuzz_splice_one(&data, &plan);
    }
}
