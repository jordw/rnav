//! Port of internal/codeindex/walk/gitignore.go: root .gitignore plus lazily
//! loaded nested ones, last match wins, matched with Go's filepath.Match.
//!
//! `compiled = true` adds the one optimisation the Go-tuned variant in
//! _gobench also gets: patterns without glob metacharacters, and `*<literal>`
//! basename patterns, are pre-classified so they skip the generic matcher.
//! The result is identical by construction (see `Kind`).

use crate::gomatch;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, RwLock};

#[derive(Clone, Debug)]
enum Kind {
    /// pattern has no `* ? [ \`: filepath.Match is plain equality.
    Literal,
    /// `*<lit>`, lit without meta or `/`, unanchored: Match(base) == base.ends_with(lit),
    /// and Match(path) can only add a hit when path == base.
    StarSuffix(String),
    Generic,
}

#[derive(Clone, Debug)]
pub struct Pattern {
    pattern: String,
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

fn has_meta(s: &str) -> bool {
    s.bytes().any(|b| matches!(b, b'*' | b'?' | b'[' | b'\\'))
}

fn read_ignore_file(path: &Path) -> Option<Vec<Pattern>> {
    let data = crate::fsx::read(path).ok()?;
    let text = String::from_utf8_lossy(&data);
    let mut out = Vec::new();
    // bufio.Scanner splits on \n and drops a trailing \r; TrimSpace removes the rest.
    for line in text.split('\n') {
        let mut line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut negated = false;
        let mut dir_only = false;
        let mut anchored = false;
        if let Some(rest) = line.strip_prefix('!') {
            negated = true;
            line = rest;
        }
        if let Some(rest) = line.strip_suffix('/') {
            dir_only = true;
            line = rest;
        }
        if line.contains('/') {
            anchored = true;
            line = line.strip_prefix('/').unwrap_or(line);
        }
        let kind = if line.contains("**") {
            Kind::Generic
        } else if !has_meta(line) {
            Kind::Literal
        } else if !anchored && line.starts_with('*') && !has_meta(&line[1..]) && !line[1..].contains('/') {
            Kind::StarSuffix(line[1..].to_string())
        } else {
            Kind::Generic
        };
        out.push(Pattern { pattern: line.to_string(), negated, dir_only, anchored, kind });
    }
    Some(out)
}

/// filepath.Base for slash paths without a trailing slash.
fn base(path: &str) -> &str {
    match path.rfind('/') {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

fn gmatch(p: &str, n: &str) -> bool {
    gomatch::matches(p, n).unwrap_or(false)
}

/// Faithful port of matchPattern.
fn match_pattern(path: &str, pattern: &str, anchored: bool) -> bool {
    if let Some(i) = pattern.find("**") {
        let prefix = pattern[..i].strip_suffix('/').unwrap_or(&pattern[..i]);
        let suffix_raw = &pattern[i + 2..];
        let suffix = suffix_raw.strip_prefix('/').unwrap_or(suffix_raw);
        if !prefix.is_empty() && !(path.starts_with(prefix) && path[prefix.len()..].starts_with('/')) && path != prefix
        {
            return false;
        }
        if suffix.is_empty() {
            return true;
        }
        if gmatch(suffix, base(path)) {
            return true;
        }
        for (i, b) in path.bytes().enumerate() {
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

fn match_compiled(path: &str, p: &Pattern) -> bool {
    match &p.kind {
        Kind::Literal => {
            if p.anchored {
                path == p.pattern
            } else {
                base(path) == p.pattern || path == p.pattern
            }
        }
        Kind::StarSuffix(lit) => base(path).ends_with(lit.as_str()),
        Kind::Generic => match_pattern(path, &p.pattern, p.anchored),
    }
}

impl Matcher {
    /// None when the root .gitignore is missing (callers fall back to DefaultIgnore).
    pub fn load(root: &Path, compiled: bool) -> Option<Matcher> {
        let patterns = read_ignore_file(&root.join(".gitignore"))?;
        Some(Matcher { root: root.to_path_buf(), patterns, nested: RwLock::new(HashMap::new()), compiled })
    }

    fn nested_patterns(&self, dir: &str) -> Arc<Vec<Pattern>> {
        if let Some(p) = self.nested.read().unwrap().get(dir) {
            return p.clone();
        }
        let p = Arc::new(read_ignore_file(&self.root.join(dir).join(".gitignore")).unwrap_or_default());
        self.nested.write().unwrap().insert(dir.to_string(), p.clone());
        p
    }

    pub fn is_ignored(&self, rel: &str, is_dir: bool) -> bool {
        let mut ignored = false;
        let mut apply = |patterns: &[Pattern], sub: &str| {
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
        apply(&self.patterns, rel);
        for (i, b) in rel.bytes().enumerate() {
            if b == b'/' {
                let pats = self.nested_patterns(&rel[..i]);
                apply(&pats, &rel[i + 1..]);
            }
        }
        ignored
    }
}
