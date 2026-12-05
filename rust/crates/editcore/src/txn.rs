//! Port of internal/edit: Transaction (transaction.go), the file locks
//! (filelock.go, filelock_unix.go), LineEnding/WithLineEnding (eol.go) and
//! FileHash/HashBytes (edit.go). The splice itself is the leanto-generated
//! `rnav_core::rnav_core::splice::splice`, from the same Lean model (and
//! proofs) as Go's internal/editcore.

use crate::gostr;
use rnav_core::rnav_core::splice as gsplice;
use rnav_core::rt::{List, Nat};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};

pub fn hex(b: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for &c in b {
        s.push(H[(c >> 4) as usize] as char);
        s.push(H[(c & 15) as usize] as char);
    }
    s
}

/// edit.HashBytes: first 16 hex chars of SHA-256.
pub fn hash_bytes(data: &[u8]) -> String {
    let sum = Sha256::digest(data);
    hex(&sum[..8])
}

/// edit.FileHash.
pub fn file_hash(path: &str) -> Result<String, String> {
    match fs::read(path) {
        Ok(d) => Ok(hash_bytes(&d)),
        Err(e) => Err(format!("filehash: {}", go_path_err("open", path, &e))),
    }
}

/// Render an io::Error like Go's *PathError: "op path: msg".
pub fn go_path_err(op: &str, path: &str, e: &std::io::Error) -> String {
    format!("{op} {path}: {}", go_errno_text(e))
}

fn go_errno_text(e: &std::io::Error) -> String {
    // Go prints syscall.Errno strings in lower case without the " (os error N)" tail.
    let s = e.to_string();
    let s = match s.find(" (os error") {
        Some(i) => s[..i].to_string(),
        None => s,
    };
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// edit.LineEnding.
pub fn line_ending(data: &[u8]) -> &'static [u8] {
    let lf = memchr::memchr_iter(b'\n', data).count();
    if lf == 0 {
        return b"";
    }
    let crlf = gostr::count(data, b"\r\n");
    if crlf > lf - crlf {
        b"\r\n"
    } else {
        b"\n"
    }
}

/// edit.WithLineEnding.
pub fn with_line_ending(text: &[u8], eol: &[u8]) -> Vec<u8> {
    if eol.is_empty() || !text.contains(&b'\n') {
        return text.to_vec();
    }
    let b = gostr::replace_all(text, b"\r\n", b"\n");
    if eol == b"\r\n" {
        gostr::replace_all(&b, b"\n", b"\r\n")
    } else {
        b
    }
}

#[derive(Clone)]
struct Pending {
    file: String,
    start: u32,
    end: u32,
    repl: Vec<u8>,
    expect_hash: String,
    close_gap: bool,
}

#[derive(Default)]
pub struct Transaction {
    edits: Vec<Pending>,
}

/// A process-unique random-ish suffix like os.CreateTemp's (a decimal u32).
fn rand_u32() -> u32 {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let mut h = RandomState::new().build_hasher();
    h.write_u64(N.fetch_add(1, Ordering::Relaxed));
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.finish() as u32
}

/// os.CreateTemp(dir, pattern) for a pattern ending in '*'.
fn create_temp(dir: &str, prefix: &str) -> std::io::Result<(File, String)> {
    let mut tries = 0;
    loop {
        let name = gostr::join(&[dir, &format!("{prefix}{}", rand_u32())]);
        match OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&name) {
            Ok(f) => return Ok((f, name)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < 10000 => tries += 1,
            Err(e) => return Err(e),
        }
    }
}

/// filepath.EvalSymlinks for an existing path (absolute in rnav's use).
fn eval_symlinks(p: &str) -> Option<String> {
    fs::canonicalize(p).ok().map(|pb| pb.to_string_lossy().into_owned())
}

fn uid() -> u32 {
    fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0)
}

/// filelock.go lockFiles: exclusive flock per file (sorted, deduped), on
/// $TMPDIR/rnav-locks-<uid>/<sha256(abs)[:12]>.lock. Best-effort.
fn lock_files(files: &[String]) -> Vec<File> {
    let tmp = std::env::var("TMPDIR").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/tmp".into());
    let dir = gostr::join(&[&tmp, &format!("rnav-locks-{}", uid())]);
    if fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).is_err() {
        return Vec::new();
    }
    let mut keys: Vec<String> =
        files.iter().map(|f| if gostr::is_abs(f) { gostr::clean(f) } else { f.clone() }).collect();
    keys.sort();
    keys.dedup();
    let mut held = Vec::new();
    for k in keys {
        let sum = Sha256::digest(k.as_bytes());
        let p = gostr::join(&[&dir, &format!("{}.lock", hex(&sum[..12]))]);
        let Ok(lf) = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(&p) else {
            continue;
        };
        if lf.lock().is_err() {
            continue;
        }
        held.push(lf);
    }
    held
}

struct Written {
    file: String,
    backup: String,
    mode: u32,
}

fn restore_backups(cause: String, completed: &[Written]) -> String {
    let mut failed = String::new();
    for w in completed {
        let orig = match fs::read(&w.backup) {
            Ok(d) => d,
            Err(e) => {
                failed += &format!("; read backup for {}: {}", w.file, go_path_err("open", &w.backup, &e));
                continue;
            }
        };
        let r = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(w.mode)
            .open(&w.file)
            .and_then(|mut f| f.write_all(&orig));
        if let Err(e) = r {
            failed +=
                &format!("; restore {}: {} (original kept in {})", w.file, go_path_err("open", &w.file, &e), w.backup);
            continue;
        }
        let _ = fs::remove_file(&w.backup);
    }
    if !failed.is_empty() {
        return format!("{cause} (additionally, rollback failed: {})", &failed[2..]);
    }
    cause
}

fn sync_dir(dir: &str) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

/// edit.spliceFile: the generated, proved splice.
pub fn splice_file(file: &str, data: Vec<u8>, edits: &[(u32, u32, Vec<u8>, bool)]) -> Result<Vec<u8>, String> {
    let es: Vec<gsplice::Edit> = edits
        .iter()
        .map(|(s, e, r, cg)| gsplice::Edit {
            start: Nat::from(*s as u64),
            stop: Nat::from(*e as u64),
            repl: List::from(r.clone()),
            close_gap: *cg,
        })
        .collect();
    match gsplice::splice(List::from(data), List::from(es)) {
        Ok(out) => Ok(out.iter().copied().collect()),
        Err(gsplice::SpliceError::OutOfRange { start, stop, len }) => {
            Err(format!("transaction: span [{start}:{stop}] out of range for {file} (len {len})"))
        }
        Err(gsplice::SpliceError::Overlap { start, stop, next_start, next_stop }) => Err(format!(
            "transaction: overlapping edits in {file}: [{start}:{stop}] and [{next_start}:{next_stop}]; nothing written"
        )),
    }
}

impl Transaction {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, file: &str, start: u32, end: u32, repl: &[u8], expect_hash: &str) {
        self.edits.push(Pending {
            file: file.into(),
            start,
            end,
            repl: repl.to_vec(),
            expect_hash: expect_hash.into(),
            close_gap: false,
        });
    }

    pub fn add_delete(&mut self, file: &str, start: u32, end: u32, expect_hash: &str) {
        self.edits.push(Pending {
            file: file.into(),
            start,
            end,
            repl: Vec::new(),
            expect_hash: expect_hash.into(),
            close_gap: true,
        });
    }

    pub fn commit(&self) -> Result<(), String> {
        let mut grouped: HashMap<String, Vec<Pending>> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for e in &self.edits {
            let mut e = e.clone();
            if let Some(real) = eval_symlinks(&e.file) {
                e.file = real;
            }
            if !grouped.contains_key(&e.file) {
                order.push(e.file.clone());
            }
            grouped.entry(e.file.clone()).or_default().push(e);
        }
        let _locks = lock_files(&order);

        struct Res {
            data: Vec<u8>,
            mode: u32,
            orig_hash: String,
        }
        let mut results: Vec<(String, Res)> = Vec::new();
        for file in &order {
            let edits = grouped.get_mut(file).unwrap();
            let data =
                fs::read(file).map_err(|e| format!("transaction: read {file}: {}", go_path_err("open", file, &e)))?;
            let got = hash_bytes(&data);
            for e in edits.iter() {
                if !e.expect_hash.is_empty() && e.expect_hash != got {
                    return Err(format!("transaction: hash mismatch on {file}: expected {}, got {got}", e.expect_hash));
                }
            }
            let eol = line_ending(&data);
            let es: Vec<(u32, u32, Vec<u8>, bool)> =
                edits.iter().map(|e| (e.start, e.end, with_line_ending(&e.repl, eol), e.close_gap)).collect();
            let data = splice_file(file, data, &es)?;
            let md = fs::metadata(file)
                .map_err(|e| format!("transaction: stat {file}: {}", go_path_err("stat", file, &e)))?;
            results.push((file.clone(), Res { data, mode: md.mode() & 0o777, orig_hash: got }));
        }

        let mut completed: Vec<Written> = Vec::new();
        for (file, res) in &results {
            let dir = gostr::dir(file);
            let orig = match fs::read(file) {
                Ok(d) => d,
                Err(e) => {
                    return Err(restore_backups(
                        format!("transaction: re-read {file} for backup: {}", go_path_err("open", file, &e)),
                        &completed,
                    ))
                }
            };
            let rh = hash_bytes(&orig);
            if rh != res.orig_hash {
                return Err(restore_backups(
                    format!(
                        "transaction: file {file} was modified externally between read and write (expected {}, got {rh})",
                        res.orig_hash
                    ),
                    &completed,
                ));
            }
            let (mut bf, bname) = match create_temp(&dir, ".rnav-backup-") {
                Ok(x) => x,
                Err(e) => {
                    return Err(restore_backups(
                        format!("transaction: create backup for {file}: {}", go_errno_text(&e)),
                        &completed,
                    ))
                }
            };
            if let Err(e) = bf.write_all(&orig).and_then(|_| bf.sync_all()) {
                drop(bf);
                let _ = fs::remove_file(&bname);
                return Err(restore_backups(
                    format!("transaction: write backup for {file}: {}", go_errno_text(&e)),
                    &completed,
                ));
            }
            drop(bf);
            let (mut tf, tname) = match create_temp(&dir, ".rnav-edit-") {
                Ok(x) => x,
                Err(e) => {
                    let _ = fs::remove_file(&bname);
                    return Err(restore_backups(
                        format!("transaction: create temp for {file}: {}", go_errno_text(&e)),
                        &completed,
                    ));
                }
            };
            if let Err(e) = tf.write_all(&res.data).and_then(|_| tf.sync_all()) {
                drop(tf);
                let _ = fs::remove_file(&tname);
                let _ = fs::remove_file(&bname);
                return Err(restore_backups(
                    format!("transaction: write temp for {file}: {}", go_errno_text(&e)),
                    &completed,
                ));
            }
            drop(tf);
            if let Err(e) = fs::set_permissions(&tname, fs::Permissions::from_mode(res.mode)) {
                let _ = fs::remove_file(&tname);
                let _ = fs::remove_file(&bname);
                return Err(restore_backups(
                    format!("transaction: chmod temp for {file}: {}", go_errno_text(&e)),
                    &completed,
                ));
            }
            if let Err(e) = fs::rename(&tname, file) {
                let _ = fs::remove_file(&tname);
                let _ = fs::remove_file(&bname);
                return Err(restore_backups(
                    format!("transaction: rename temp to {file}: {}", go_errno_text(&e)),
                    &completed,
                ));
            }
            sync_dir(&dir);
            completed.push(Written { file: file.clone(), backup: bname, mode: res.mode });
        }
        for w in &completed {
            let _ = fs::remove_file(&w.backup);
        }
        Ok(())
    }
}
