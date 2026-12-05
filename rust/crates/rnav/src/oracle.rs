//! Symbols and loop spans per file.
//!
//! TODO(spike): rnav derives these from its 16 hand-written parsers
//! (internal/codeindex/ondemand) and internal/loops, neither of which is
//! ported here (another agent owns rust/crates/parsers). Until they are, the
//! Rust binary reads them from a sidecar the Go code writes
//! (`go run ./tools/rsoracle <repo> <dir>`), named by RNAV_RS_ORACLE.
//! Without RNAV_RS_ORACLE every file has no symbols and no loops, which only
//! drops the `[Symbol]` / `[in loop: …]` annotations.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone)]
pub struct Symbol {
    pub name: Vec<u8>,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone)]
pub struct Loop {
    pub kind: String,
    pub line: i64,
    pub col: i64,
    pub end_line: i64,
    pub end_col: i64,
}

impl Loop {
    fn contains(&self, line: i64, col: i64) -> bool {
        if line < self.line || line > self.end_line {
            return false;
        }
        if col <= 0 {
            if line == self.line {
                return self.line == self.end_line;
            }
            return true;
        }
        if line == self.line && col < self.col {
            return false;
        }
        if line == self.end_line && col > self.end_col {
            return false;
        }
        true
    }
}

#[derive(Default, Clone)]
pub struct FileInfo {
    pub symbols: Vec<Symbol>,
    pub loops: Vec<Loop>,
}

impl FileInfo {
    /// loops.Info.At.
    pub fn loop_at(&self, line: i64, cols: &[i64]) -> Option<(&Loop, i64)> {
        if self.loops.is_empty() {
            return None;
        }
        let zero = [0i64];
        let cols = if cols.is_empty() { &zero[..] } else { cols };
        let mut best: Option<&Loop> = None;
        let mut depth = 0;
        for &c in cols {
            let mut b = None;
            let mut d = 0;
            for l in &self.loops {
                if l.line > line {
                    break;
                }
                if l.contains(line, c) {
                    d += 1;
                    b = Some(l);
                }
            }
            if d > depth {
                best = b;
                depth = d;
            }
        }
        best.map(|b| (b, depth))
    }

    /// dispatch.enclosingSymbol: smallest span containing line; first wins ties.
    pub fn enclosing(&self, line: u32) -> Option<&Symbol> {
        let mut best: Option<&Symbol> = None;
        for s in &self.symbols {
            if s.start <= line && line <= s.end {
                match best {
                    None => best = Some(s),
                    Some(b) => {
                        if (s.end.wrapping_sub(s.start)) < (b.end.wrapping_sub(b.start)) {
                            best = Some(s)
                        }
                    }
                }
            }
        }
        best
    }
}

pub struct Oracle {
    dir: Option<PathBuf>,
    cache: RefCell<HashMap<String, std::rc::Rc<FileInfo>>>,
}

impl Oracle {
    pub fn from_env() -> Self {
        Oracle { dir: std::env::var_os("RNAV_RS_ORACLE").map(PathBuf::from), cache: RefCell::new(HashMap::new()) }
    }

    pub fn get(&self, rel: &str) -> std::rc::Rc<FileInfo> {
        if let Some(fi) = self.cache.borrow().get(rel) {
            return fi.clone();
        }
        let mut fi = FileInfo::default();
        if let Some(dir) = &self.dir {
            if let Ok(data) = std::fs::read(dir.join(format!("{}.o", rel))) {
                for line in data.split(|&b| b == b'\n') {
                    if line.starts_with(b"S ") {
                        let mut it = line[2..].splitn(3, |&b| b == b' ');
                        let a = num(it.next());
                        let b = num(it.next());
                        let name = it.next().unwrap_or(b"").to_vec();
                        fi.symbols.push(Symbol { name, start: a as u32, end: b as u32 });
                    } else if line.starts_with(b"L ") {
                        let mut it = line[2..].splitn(5, |&b| b == b' ');
                        let l = num(it.next());
                        let c = num(it.next());
                        let el = num(it.next());
                        let ec = num(it.next());
                        let kind = String::from_utf8_lossy(it.next().unwrap_or(b"")).into_owned();
                        fi.loops.push(Loop { kind, line: l, col: c, end_line: el, end_col: ec });
                    }
                }
            }
        }
        let fi = std::rc::Rc::new(fi);
        self.cache.borrow_mut().insert(rel.to_string(), fi.clone());
        fi
    }
}

fn num(b: Option<&[u8]>) -> i64 {
    b.and_then(|b| std::str::from_utf8(b).ok()).and_then(|s| s.parse().ok()).unwrap_or(0)
}
