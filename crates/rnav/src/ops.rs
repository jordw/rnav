//! Typed internal operations shared by `batch`, `query`, `transform`, and `argument`.
//! All byte spans address the original file bytes validated by SHA-256 hash.
use crate::edit::{diff, plan, span_guard, txn};
use crate::refscmd::SyntaxDetail;
use crate::selection::Filter;
use crate::{bstr, extract, files, refscmd, symstore, verify, walk};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ErrorKind {
    Stale,
    Invalid,
}

#[derive(Clone, Debug)]
pub(crate) struct OpsError {
    pub kind: ErrorKind,
    pub message: String,
}

impl OpsError {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self { kind: ErrorKind::Invalid, message: msg.into() }
    }

    pub fn stale(msg: impl Into<String>) -> Self {
        Self { kind: ErrorKind::Stale, message: msg.into() }
    }
}

impl fmt::Display for OpsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ArgAction {
    Replace,
    Insert,
    Drop,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Target {
    Create { path: String, content: String },
    Edit { path: String, hash: String, changes: Vec<Change> },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Change {
    Argument {
        start: u32,
        name: String,
        index: usize,
        action: ArgAction,
        #[serde(default)]
        new: String,
    },
    Span {
        start: u32,
        end: u32,
        old: String,
        new: String,
    },
    Literal {
        old: String,
        new: String,
        #[serde(default)]
        all: bool,
    },
    Drop {
        name: String,
        start: u32,
        end: u32,
    },
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct RefRow {
    pub path: String,
    pub hash: String,
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub col: usize,
    pub name: String,
    pub role: &'static str,
    pub classification: &'static str,
    pub language: &'static str,
    pub is_test: bool,
    pub text: String,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub syntax: Option<SyntaxDetail>,
}

impl RefRow {
    pub fn is_def(&self) -> bool {
        matches!(self.role, "def" | "decl")
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SymRow {
    pub path: String,
    pub hash: String,
    pub name: String,
    pub kind: &'static str,
    pub language: &'static str,
    pub line: u32,
    pub end_line: u32,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct VerifyOutcome {
    pub code: i32,
    pub output: String,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct ApplyOutcome {
    pub applied: bool,
    pub paths: Vec<String>,
    pub count: usize,
    pub diff: String,
    pub verification: Option<VerifyOutcome>,
}

pub(crate) type Splice = (u32, u32, Vec<u8>, bool);

pub(crate) fn identifier(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_numeric())
        && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

fn language(path: &str) -> &'static str {
    symstore::lang_of(path).map_or("", |(id, _)| id)
}

/// JSON paths are UTF-8 slash paths. Do not silently conflate different byte paths.
pub(crate) fn utf8(s: &str) -> Result<String, OpsError> {
    String::from_utf8(bstr::dec(s).into_owned()).map_err(|_| OpsError::invalid("non-UTF-8 path in selection"))
}

pub(crate) fn checked_path(root: &str, path: &str) -> Result<String, OpsError> {
    let mut abs = bstr::os(root);
    for part in path.split('/') {
        if matches!(part, "" | "." | "..") || part.eq_ignore_ascii_case(".git") || part.contains(['\\', ':', '\0']) {
            return Err(OpsError::invalid(format!("invalid repository path: {path}")));
        }
        abs.push(part);
        match abs.symlink_metadata() {
            Ok(m) if !m.is_file() && !m.is_dir() => {
                return Err(OpsError::invalid(format!("unsupported path or symlink: {path}")));
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(OpsError::invalid(format!("{path}: {e}")));
            }
            _ => {}
        }
    }
    Ok(bstr::from_os(abs.as_os_str()))
}

pub(crate) fn list_files(root: &str, pattern: &str) -> Result<Vec<String>, OpsError> {
    let mut paths = walk::Walker::new(&bstr::os(root))
        .collect()
        .into_iter()
        .filter(|p| files::match_glob(pattern.as_bytes(), p))
        .map(|p| utf8(&p))
        .collect::<Result<Vec<_>, _>>()?;
    paths.sort();
    Ok(paths)
}

pub(crate) fn select_refs(
    root: &str,
    name: &str,
    include_noncode: bool,
    syntax: bool,
    filter: &Filter,
) -> Result<Vec<RefRow>, OpsError> {
    if name.is_empty() {
        return Err(OpsError::invalid("empty reference name"));
    }
    let scope = filter.scope.as_deref().unwrap_or("");
    let norms = files::scope_norms(root, scope);
    let home = files::home_rnav_dir(&bstr::os(root));
    let mut cache = refscmd::Files::default();
    let mut hashes = HashMap::new();
    let mut rows = Vec::new();
    for h in refscmd::find(root, &home, name.as_bytes(), &|p| files::in_scope(p, scope, &norms)) {
        if !filter.accepts(&h, name.as_bytes()) {
            continue;
        }
        let classification = match h.occ.class {
            refs::Class::Code => "code",
            refs::Class::Comment => "comment",
            refs::Class::String => "string",
        };
        if classification != "code" && !include_noncode {
            continue;
        }
        let file_hash = hashes
            .entry(h.rel.clone())
            .or_insert_with(|| {
                cache.use_snapshot(&h.abs, &h.data);
                txn::hash_bytes(&h.data)
            })
            .clone();
        let role = if classification == "code" {
            refscmd::role(&mut cache, &h, name.as_bytes()).map_err(|_| OpsError::invalid("invalid reference line"))?
        } else {
            classification
        };
        let start = h.occ.byte;
        let detail = syntax.then(|| cache.syntax(&h, name.as_bytes(), role));
        rows.push(RefRow {
            path: utf8(&h.rel)?,
            hash: file_hash,
            start,
            end: start + name.len(),
            line: h.occ.line,
            col: h.occ.col,
            name: name.to_owned(),
            role,
            classification,
            language: language(&h.rel),
            is_test: refscmd::where_(&h.abs) == "test",
            text: String::from_utf8_lossy(&plan::line_text_at(&h.data, start)).into_owned(),
            syntax: detail,
        });
    }
    Ok(rows)
}

pub(crate) fn list_symbols(
    root: &str,
    path: Option<&str>,
    kind: Option<&str>,
    name: Option<&str>,
) -> Result<Vec<SymRow>, OpsError> {
    let paths = match path {
        Some(p) => vec![p.to_owned()],
        None => walk::Walker::new(&bstr::os(root))
            .collect()
            .into_iter()
            .filter(|p| parsers::types::lang_for_path(p).is_some())
            .map(|p| utf8(&p))
            .collect::<Result<Vec<_>, _>>()?,
    };
    let mut rows = Vec::new();
    for path in paths {
        let abs = checked_path(root, &path)?;
        let data = plan::read_source(&abs).map_err(OpsError::invalid)?;
        let hash = txn::hash_bytes(&data);
        for s in extract::parse_symbols(&abs, &data) {
            if kind.is_some_and(|k| k != s.typ) || name.is_some_and(|n| n.as_bytes() != s.name) {
                continue;
            }
            rows.push(SymRow {
                path: path.clone(),
                hash: hash.clone(),
                name: String::from_utf8_lossy(&s.name).into_owned(),
                kind: s.typ,
                language: language(&abs),
                line: s.start_line,
                end_line: s.end_line,
                start: s.start_byte,
                end: s.end_byte,
            });
        }
    }
    Ok(rows)
}

pub(crate) fn splice_argument(
    abs: &str,
    src: &str,
    end: u32,
    index: usize,
    action: ArgAction,
    new: &str,
) -> Result<Splice, OpsError> {
    use parsers::arguments::call_layout;
    let err = || OpsError::invalid(format!("unsafe call or invalid argument index {index} in {abs} at byte {end}"));
    let tail = src.get(end as usize..).ok_or_else(err)?;
    let open = src.len() - tail.trim_start_matches([' ', '\t']).len();
    let ext = abs.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let layout = call_layout(src.as_bytes(), open, &ext).ok_or_else(err)?;
    let args = &layout.args;
    let sep = |at: usize| {
        let line = &src[..at];
        let indent = line.rsplit('\n').next().unwrap_or("");
        if line.contains('\n') && indent.trim().is_empty() {
            format!(",\n{indent}")
        } else {
            ", ".into()
        }
    };
    if !matches!(action, ArgAction::Drop) {
        let check = format!("({new})");
        let v = call_layout(check.as_bytes(), 0, &ext).ok_or_else(err)?;
        if v.args.len() != 1 || !v.commas.is_empty() || v.close != check.len() - 1 || new.contains('\0') {
            return Err(err());
        }
    }
    let (range, repl) = match action {
        ArgAction::Replace => (args.get(index).ok_or_else(err)?.clone(), new.to_owned()),
        ArgAction::Insert if index == args.len() => {
            if let Some(last) = args.last() {
                (last.end..last.end, format!("{}{new}", sep(last.start)))
            } else {
                if !src[open + 1..layout.close].trim().is_empty() {
                    return Err(err());
                }
                (open + 1..open + 1, new.to_owned())
            }
        }
        ArgAction::Insert => {
            let at = args.get(index).ok_or_else(err)?.start;
            (at..at, format!("{new}{}", sep(at)))
        }
        ArgAction::Drop => {
            let item = args.get(index).ok_or_else(err)?;
            let mut span = item.clone();
            if let Some(&comma) = layout.commas.get(index) {
                if !src[item.end..comma].trim().is_empty() {
                    return Err(err());
                }
                span.end = comma + 1;
                if let Some(next) = args.get(index + 1) {
                    if src[span.end..next.start].trim().is_empty() {
                        span.end = next.start;
                    }
                }
            } else if index > 0 {
                span.start = layout.commas[index - 1];
                if !src[span.start + 1..item.start].trim().is_empty() {
                    return Err(err());
                }
            }
            (span, String::new())
        }
    };
    Ok((
        range.start as u32,
        range.end as u32,
        txn::with_line_ending(repl.as_bytes(), txn::line_ending(src.as_bytes())),
        false,
    ))
}

fn spans(abs: &str, source: &str, changes: Vec<Change>) -> Result<Vec<Splice>, OpsError> {
    if source.len() > u32::MAX as usize || changes.is_empty() || source.contains('\0') {
        return Err(OpsError::invalid(format!("unsupported file or empty edit: {abs}")));
    }
    let data = source.as_bytes();
    let eol = txn::line_ending(data);
    let mut edits = Vec::new();
    let mut symbols = None;
    for change in changes {
        match change {
            Change::Argument { start, name, index, action, new } => {
                let pos = start as usize;
                if name.is_empty() || !source.get(pos..).is_some_and(|s| s.starts_with(&name)) {
                    return Err(OpsError::stale(format!("stale selection: argument in {abs}")));
                }
                edits.push(splice_argument(abs, source, (pos + name.len()) as u32, index, action, &new)?);
            }
            Change::Span { start, end, old, new } => {
                if old.is_empty() || source.get(start as usize..end as usize) != Some(&old) {
                    return Err(OpsError::stale(format!("stale selection: span mismatch in {abs}")));
                }
                edits.push((start, end, txn::with_line_ending(new.as_bytes(), eol), false));
            }
            Change::Literal { old, new, all } => {
                if old.is_empty() {
                    return Err(OpsError::invalid("empty literal"));
                }
                let (old, new) = plan::adapt_eol(data, old.as_bytes(), new.as_bytes());
                let before = edits.len();
                for i in memchr::memmem::find_iter(data, &old) {
                    edits.push((i as u32, (i + old.len()) as u32, txn::with_line_ending(&new, eol), false));
                }
                let n = edits.len() - before;
                if n == 0 || (!all && n != 1) {
                    return Err(OpsError::invalid(format!("literal matched {n} sites in {abs}")));
                }
            }
            Change::Drop { name, start, end } => {
                let syms = symbols.get_or_insert_with(|| extract::parse_symbols(abs, data));
                let selected = syms.iter().filter(|s| s.start_byte == start && s.end_byte == end).collect::<Vec<_>>();
                if start >= end
                    || selected.len() != 1
                    || selected[0].name != name.as_bytes()
                    || source
                        .get(start as usize..end as usize)
                        .is_none_or(|s| span_guard::leaves_bracket_open(s.as_bytes()))
                {
                    return Err(OpsError::invalid(format!("ambiguous or unsafe symbol span in {abs}")));
                }
                edits.push((start, end, Vec::new(), true));
            }
        }
    }
    Ok(edits)
}

pub(crate) fn apply_targets(
    root: &str,
    targets: Vec<Target>,
    commit: bool,
    check: bool,
    samples: &[&str],
) -> Result<ApplyOutcome, OpsError> {
    if targets.is_empty() {
        return Err(OpsError::invalid("empty batch"));
    }
    let mut tx = txn::Transaction::new();
    let mut creates = Vec::new();
    let mut paths = Vec::new();
    let mut changed = Vec::new();
    let mut seen = HashSet::new();
    let mut preview = Vec::new();
    let mut count = 0;
    for target in targets {
        let path = match &target {
            Target::Create { path, .. } | Target::Edit { path, .. } => path.clone(),
        };
        let abs = checked_path(root, &path)?;
        if !seen.insert(txn::lock_key(&abs)) {
            return Err(OpsError::invalid(format!("duplicate target: {path}")));
        }
        let label = bstr::enc(path.as_bytes());
        match target {
            Target::Create { content, .. } => {
                txn::require_absent(&abs).map_err(OpsError::invalid)?;
                if !commit {
                    preview.extend_from_slice(format!("create {path}\n").as_bytes());
                    preview.extend(diff::unified_diff(&label, b"", content.as_bytes()));
                }
                creates.push((abs.clone(), content.into_bytes()));
                count += 1;
            }
            Target::Edit { hash, changes, .. } => {
                let data = plan::read_source(&abs).map_err(|e| OpsError::stale(format!("stale selection: {e}")))?;
                if txn::hash_bytes(&data) != hash {
                    return Err(OpsError::stale(format!("stale selection: {path}")));
                }
                let src = std::str::from_utf8(&data).map_err(|_| OpsError::invalid("expected UTF-8 source"))?;
                let edits = spans(&abs, src, changes)?;
                count += edits.len();
                if commit && samples.contains(&path.as_str()) {
                    let new = txn::splice_file(&abs, data.clone(), &edits).map_err(OpsError::invalid)?;
                    let diff_bytes = diff::unified_diff(&label, &data, &new);
                    let text = String::from_utf8_lossy(&diff_bytes);
                    for line in text.lines().filter(|l| l.starts_with(['-', '+'])).take(10) {
                        preview.extend(line.chars().take(240).collect::<String>().as_bytes());
                        preview.push(b'\n');
                    }
                }
                if commit {
                    for (start, end, repl, drop) in edits {
                        if drop {
                            tx.add_delete(&abs, start, end, &hash);
                        } else {
                            tx.add(&abs, start, end, &repl, &hash);
                        }
                    }
                } else {
                    let new = txn::splice_file(&abs, data.clone(), &edits).map_err(OpsError::invalid)?;
                    preview.extend(diff::unified_diff(&label, &data, &new));
                }
            }
        }
        changed.push(abs);
        paths.push(path);
    }
    let mut verification = None;
    if commit {
        tx.commit_with_creates(&creates).map_err(|e| {
            if e.starts_with("transaction: hash mismatch") {
                OpsError::stale(e)
            } else {
                OpsError::invalid(e)
            }
        })?;
        if check {
            let mut out = files::Out { stdout: vec![], stderr: vec![] };
            let code = match verify::run_verify(root, verify::Mode::All, &changed, &mut out) {
                Ok(()) => 0,
                Err(files::Exit(c)) => c,
            };
            out.stdout.extend(out.stderr);
            verification = Some(VerifyOutcome { code, output: String::from_utf8_lossy(&out.stdout).into_owned() });
        }
    }
    Ok(ApplyOutcome {
        applied: commit,
        paths,
        count,
        diff: String::from_utf8_lossy(&preview).into_owned(),
        verification,
    })
}
