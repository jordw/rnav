//! Symbols and loop spans per hit file, for `files`'s `[Symbol]` and
//! `[in loop: …]` annotations, computed natively as Go computes them:
//!
//! - symbols: `ondemand.OnDemand.GetSymbolsByFile` (`parseFile`: stat, then
//!   `Parseable`, then read, then `Parse`; any error is "no symbols"), on the
//!   parsers crate. `resolveReceivers` changes only types, which `files`
//!   never prints, so it is not needed here.
//! - loops: `loops.Cache.Get` (`loops.rs`).
//!
//! Each file is parsed and analyzed at most once per run, and only when a
//! hit asks. Parsers recurse per nesting level, so the caller runs on a big
//! stack (main.rs runs `files` on one, as Go's goroutine stacks grow).
use crate::loops::{self, Loop};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

pub struct Symbol {
    pub name: Vec<u8>,
    pub start: u32,
    pub end: u32,
}

/// dispatch.enclosingSymbol: the smallest span containing line (uint32
/// span arithmetic, as Go's); the first wins ties.
pub fn enclosing(syms: &[Symbol], line: i64) -> Option<&Symbol> {
    let mut best: Option<&Symbol> = None;
    for s in syms {
        if s.start as i64 <= line && line <= s.end as i64 {
            match best {
                Some(b) if s.end.wrapping_sub(s.start) >= b.end.wrapping_sub(b.start) => {}
                _ => best = Some(s),
            }
        }
    }
    best
}

/// GetSymbolsByFile for the absolute path `abs`.
pub fn parse_symbols(abs: &Path) -> Vec<Symbol> {
    use parsers::types::{lang_for_path, parse_lang};
    if std::fs::metadata(abs).is_err() {
        return Vec::new();
    }
    let p = abs.to_string_lossy();
    let Some(lang) = lang_for_path(&p) else { return Vec::new() };
    let Ok(data) = crate::fsx::read(abs) else { return Vec::new() };
    crate::extract::parsing(&p, || parse_lang(lang, &data))
        .into_iter()
        .map(|s| Symbol { name: s.name, start: s.start_line, end: s.end_line })
        .collect()
}

/// loops.Cache.Get's analysis for `abs`: empty when unsupported or unreadable.
pub fn analyze_loops(abs: &Path) -> Vec<Loop> {
    #[cfg(unix)]
    let p = std::os::unix::ffi::OsStrExt::as_bytes(abs.as_os_str());
    #[cfg(not(unix))]
    let p = abs.to_string_lossy();
    #[cfg(not(unix))]
    let p = p.as_bytes();
    let Some(l) = loops::lang(p) else { return Vec::new() };
    match crate::fsx::read(abs) {
        Ok(src) => loops::analyze(l, &src),
        Err(_) => Vec::new(),
    }
}

/// Per-run caches keyed by repo-relative path.
pub struct Cache<'a> {
    root: &'a Path,
    syms: RefCell<HashMap<String, Rc<Vec<Symbol>>>>,
    loops: RefCell<HashMap<String, Rc<Vec<Loop>>>>,
}

impl<'a> Cache<'a> {
    pub fn new(root: &'a Path) -> Self {
        Cache { root, syms: RefCell::default(), loops: RefCell::default() }
    }

    /// filepath.Join(root, rel): Go's hit path (OS separators; it is what
    /// a parser panic names under RNAV_DEBUG).
    fn abs(&self, rel: &str) -> std::path::PathBuf {
        match self.root.to_str() {
            Some(r) => crate::gopath::OS.join(&[r, rel]).into(),
            None => self.root.join(rel),
        }
    }

    pub fn symbols(&self, rel: &str) -> Rc<Vec<Symbol>> {
        if let Some(v) = self.syms.borrow().get(rel) {
            return v.clone();
        }
        let v = Rc::new(parse_symbols(&self.abs(rel)));
        self.syms.borrow_mut().insert(rel.to_string(), v.clone());
        v
    }

    pub fn loops(&self, rel: &str) -> Rc<Vec<Loop>> {
        if let Some(v) = self.loops.borrow().get(rel) {
            return v.clone();
        }
        let v = Rc::new(analyze_loops(&self.abs(rel)));
        self.loops.borrow_mut().insert(rel.to_string(), v.clone());
        v
    }
}

/// `rnav __symdump <root> <out>` (test hook, never on NATIVE): Go's
/// `tools/rsoracle <root> <out>` format, from the Rust code paths above, so
/// `diff -r` checks every walked file's symbols and loops against Go.
pub fn dump(root: &Path, out: &Path) -> i32 {
    use std::io::Write;
    let paths = crate::walk::Walker::new(root).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || loop {
        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if i >= paths.len() {
            break;
        }
        let abs = root.join(&paths[i]);
        let syms = parse_symbols(&abs);
        let lps = analyze_loops(&abs);
        if syms.is_empty() && lps.is_empty() {
            continue;
        }
        let mut b = Vec::new();
        for s in &syms {
            b.extend_from_slice(format!("S {} {} ", s.start, s.end).as_bytes());
            b.extend_from_slice(&s.name);
            b.push(b'\n');
        }
        for l in &lps {
            b.extend_from_slice(format!("L {} {} {} {} {}\n", l.line, l.col, l.end_line, l.end_col, l.kind).as_bytes());
        }
        let dst = out.join(format!("{}.o", paths[i]));
        let _ = std::fs::create_dir_all(dst.parent().unwrap());
        if let Ok(mut f) = std::fs::File::create(&dst) {
            let _ = f.write_all(&b);
        }
    };
    std::thread::scope(|s| {
        for _ in 0..crate::walk::num_cpu() {
            let _ = std::thread::Builder::new().stack_size(crate::extract::PARSE_STACK).spawn_scoped(s, work);
        }
    });
    eprintln!("rsoracle: {} files", paths.len());
    0
}
