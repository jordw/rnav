//! The walk's .gitignore: root .gitignore plus lazily loaded nested ones,
//! last match wins, matched with Go's filepath.Match.
//!
//! `compiled = true` adds one optimisation: patterns without glob
//! metacharacters, and `*<literal>` basename patterns, are pre-classified so
//! they skip the generic matcher.
//! The result is identical by construction (see `Kind`).

use crate::globmatch;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, RwLock};

#[derive(Clone, Debug)]
enum Kind {
    /// pattern has no `* ? [ \`: filepath.Match is plain equality.
    Literal,
    /// `*<lit>`, lit without meta or `/`, unanchored: Match(base) == base.ends_with(lit),
    /// and Match(path) can only add a hit when path == base.
    StarSuffix(Vec<u8>),
    Generic,
}

/// Patterns and paths are matched as raw bytes (a `.gitignore` is read as
/// bytes, paths come `bstr`-encoded and are decoded once per test).
#[derive(Clone, Debug)]
pub struct Pattern {
    pattern: Vec<u8>,
    negated: bool,
    dir_only: bool,
    anchored: bool,
    kind: Kind,
}

pub struct Matcher {
    root: std::path::PathBuf,
    patterns: Vec<Pattern>,
    nested: RwLock<HashMap<String, Arc<Vec<Pattern>>>>,
    compiled: bool,
}

fn has_meta(s: &[u8]) -> bool {
    s.iter().any(|b| matches!(b, b'*' | b'?' | b'[' | b'\\'))
}

fn read_ignore_file(path: &Path) -> Option<Vec<Pattern>> {
    let data = crate::fsx::read(path).ok()?;
    let mut out = Vec::new();
    // bufio.Scanner splits on \n and drops a trailing \r; TrimSpace removes the rest.
    for line in data.split(|&b| b == b'\n') {
        let mut line = crate::textcompat::trim_space(line);
        if line.is_empty() || line[0] == b'#' {
            continue;
        }
        let mut negated = false;
        let mut dir_only = false;
        let mut anchored = false;
        if let Some(rest) = line.strip_prefix(b"!") {
            negated = true;
            line = rest;
        }
        if let Some(rest) = line.strip_suffix(b"/") {
            dir_only = true;
            line = rest;
        }
        if line.contains(&b'/') {
            anchored = true;
            line = line.strip_prefix(b"/").unwrap_or(line);
        }
        let kind = if find(line, b"**").is_some() {
            Kind::Generic
        } else if !has_meta(line) {
            Kind::Literal
        } else if !anchored && line[0] == b'*' && !has_meta(&line[1..]) && !line[1..].contains(&b'/') {
            Kind::StarSuffix(line[1..].to_vec())
        } else {
            Kind::Generic
        };
        out.push(Pattern { pattern: line.to_vec(), negated, dir_only, anchored, kind });
    }
    Some(out)
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// filepath.Base for slash paths without a trailing slash.
fn base(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&b| b == b'/') {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

fn gmatch(p: &[u8], n: &[u8]) -> bool {
    globmatch::match_bytes(p, n).unwrap_or(false)
}

/// `path` is `prefix` followed by a `/`-separated remainder.
fn is_under(path: &[u8], prefix: &[u8]) -> bool {
    path.starts_with(prefix) && path[prefix.len()..].starts_with(b"/")
}

/// One pattern against a slash path: `**` spans directories; an anchored
/// pattern matches the whole path, else the basename or the whole path.
fn match_pattern(path: &[u8], pattern: &[u8], anchored: bool) -> bool {
    if let Some(i) = find(pattern, b"**") {
        let prefix = pattern[..i].strip_suffix(b"/").unwrap_or(&pattern[..i]);
        let suffix_raw = &pattern[i + 2..];
        let suffix = suffix_raw.strip_prefix(b"/").unwrap_or(suffix_raw);
        if !prefix.is_empty() && !is_under(path, prefix) && path != prefix {
            return false;
        }
        if suffix.is_empty() {
            return true;
        }
        if gmatch(suffix, base(path)) {
            return true;
        }
        for (i, &b) in path.iter().enumerate() {
            if b == b'/' && gmatch(suffix, &path[i + 1..]) {
                return true;
            }
        }
        return false;
    }
    if anchored {
        return gmatch(pattern, path);
    }
    gmatch(pattern, base(path)) || gmatch(pattern, path)
}

fn match_compiled(path: &[u8], p: &Pattern) -> bool {
    match &p.kind {
        Kind::Literal => {
            if p.anchored {
                path == p.pattern
            } else {
                base(path) == p.pattern || path == p.pattern
            }
        }
        Kind::StarSuffix(lit) => base(path).ends_with(lit),
        Kind::Generic => match_pattern(path, &p.pattern, p.anchored),
    }
}

impl Matcher {
    /// None when the root .gitignore is missing (callers fall back to DEFAULT_IGNORE).
    pub fn load(root: &Path, compiled: bool) -> Option<Matcher> {
        let patterns = read_ignore_file(&root.join(".gitignore"))?;
        Some(Matcher { root: root.to_path_buf(), patterns, nested: RwLock::new(HashMap::new()), compiled })
    }

    fn nested_patterns(&self, dir: &str) -> Arc<Vec<Pattern>> {
        if let Some(p) = self.nested.read().unwrap().get(dir) {
            return p.clone();
        }
        let p = Arc::new(read_ignore_file(&crate::bstr::join(&self.root, dir).join(".gitignore")).unwrap_or_default());
        self.nested.write().unwrap().insert(dir.to_string(), p.clone());
        p
    }

    pub fn is_ignored(&self, rel: &str, is_dir: bool) -> bool {
        let mut ignored = false;
        let mut apply = |patterns: &[Pattern], sub: &[u8]| {
            for p in patterns {
                if p.dir_only && !is_dir {
                    continue;
                }
                let hit =
                    if self.compiled { match_compiled(sub, p) } else { match_pattern(sub, &p.pattern, p.anchored) };
                if hit {
                    ignored = !p.negated;
                }
            }
        };
        apply(&self.patterns, &crate::bstr::dec(rel));
        for (i, b) in rel.bytes().enumerate() {
            if b == b'/' {
                let pats = self.nested_patterns(&rel[..i]);
                apply(&pats, &crate::bstr::dec(&rel[i + 1..]));
            }
        }
        ignored
    }
}
