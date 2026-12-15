//! Versioned JSON transport for scripts. All spans refer to the original bytes.
use crate::edit::{diff, plan, span_guard, txn};
use crate::{bstr, extract, files, refscmd, symstore, verify, walk};
pub(crate) mod argument;
pub(crate) mod transform;
use crate::selection::Filter;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    schema: u32,
    request: Request,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Files {
        pattern: String,
    },
    Refs {
        name: String,
        #[serde(default)]
        include_noncode: bool,
        #[serde(default)]
        syntax: bool,
        #[serde(default)]
        filter: Filter,
    },
    Symbols {
        path: Option<String>,
        package: Option<String>,
        kind: Option<String>,
        name: Option<String>,
    },
    Plan {
        files: Vec<Target>,
    },
    Commit {
        files: Vec<Target>,
        #[serde(default)]
        verify: bool,
    },
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Target {
    Create { path: String, content: String },
    Edit { path: String, hash: String, changes: Vec<Change> },
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Change {
    Argument {
        start: u32,
        name: String,
        index: usize,
        action: argument::Action,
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

fn language(path: &str) -> &str {
    symstore::lang_of(path).map_or("", |(id, _)| id)
}

// JSON paths are UTF-8 slash paths. Do not silently conflate different byte paths.
fn utf8(s: &str) -> Result<String, String> {
    String::from_utf8(bstr::dec(s).into_owned()).map_err(|_| "non-UTF-8 path in selection".into())
}

fn checked_path(root: &str, path: &str) -> Result<String, String> {
    let mut abs = bstr::os(root);
    for part in path.split('/') {
        if matches!(part, "" | "." | "..") || part.eq_ignore_ascii_case(".git") || part.contains(['\\', ':', '\0']) {
            return Err(format!("invalid repository path: {path}"));
        }
        abs.push(part);
        match abs.symlink_metadata() {
            Ok(m) if !m.is_file() && !m.is_dir() => return Err(format!("unsupported path or symlink: {path}")),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{path}: {e}")),
            _ => {}
        }
    }
    Ok(bstr::from_os(abs.as_os_str()))
}

fn references(
    root: &str,
    name: &str,
    include_noncode: bool,
    syntax: bool,
    mut filter: Filter,
) -> Result<Value, String> {
    filter.normalize(root, root)?;
    selected(root, name, include_noncode, syntax, filter, false)
}

fn selected(
    root: &str,
    name: &str,
    include_noncode: bool,
    syntax: bool,
    mut filter: Filter,
    show_imports: bool,
) -> Result<Value, String> {
    if name.is_empty() {
        return Err("empty reference name".into());
    }
    let home = files::home_rnav_dir(&bstr::os(root));
    let mut cache = refscmd::Files::default();
    let mut hashes = HashMap::new();
    let mut rows = Vec::new();
    for h in refscmd::find(root, &home, name.as_bytes(), &|p| filter.path(p)) {
        if !filter.accepts(&h, name.as_bytes()) {
            continue;
        }
        let class = match h.occ.class {
            refs::Class::Code => "code",
            refs::Class::Comment => "comment",
            refs::Class::String => "string",
        };
        if class != "code" && !include_noncode {
            continue;
        }
        let file_hash = hashes.entry(h.rel.clone()).or_insert_with(|| {
            cache.use_snapshot(&h.abs, &h.data);
            txn::hash_bytes(&h.data)
        });
        let role = if class == "code" {
            refscmd::role(&mut cache, &h, name.as_bytes()).map_err(|_| "invalid reference line")?
        } else {
            class
        };
        let start = h.occ.byte;
        let mut row = json!({"path":utf8(&h.rel)?,"hash":file_hash,"start":start,"end":start+name.len(),
            "line":h.occ.line,"col":h.occ.col,"name":name,"role":role,"classification":class,
            "language":language(&h.rel),"is_test":refscmd::where_(&h.abs)=="test",
            "text":String::from_utf8_lossy(&plan::line_text_at(&h.data,start))});
        if syntax {
            if let Value::Object(fields) = cache.syntax(&h, name.as_bytes(), role) {
                row.as_object_mut().unwrap().extend(fields);
            }
        }
        if show_imports || filter.aliases || filter.import_path.is_some() {
            if let Some((path, explicit)) = filter.import(&h) {
                row["import_path"] = json!(path.as_ref());
                row["confidence"] = json!(if *explicit { "explicit" } else { "inferred" });
            }
        }
        rows.push(row);
    }
    Ok(json!({"references":rows}))
}

fn symbols(
    root: &str,
    path: Option<String>,
    kind: Option<String>,
    name: Option<String>,
    package: Option<String>,
) -> Result<Value, String> {
    let dir = package.map(|d| crate::selection::package_dir(root, root, &d)).transpose()?;
    let paths = match path {
        Some(p) => vec![p],
        None => walk::Walker::new(&bstr::os(root))
            .collect()
            .into_iter()
            .filter(|p| parsers::types::lang_for_path(p).is_some())
            .map(|p| utf8(&p))
            .collect::<Result<Vec<_>, _>>()?,
    };
    let mut rows = Vec::new();
    for path in paths {
        if dir.as_ref().is_some_and(|d| !crate::selection::in_package(&path, d)) {
            continue;
        }
        let abs = checked_path(root, &path)?;
        let data = plan::read_source(&abs)?;
        if dir.is_some() && !crate::selection::member(&path, &data) {
            continue;
        }
        let hash = txn::hash_bytes(&data);
        for s in extract::parse_symbols(&abs, &data) {
            if kind.as_deref().is_some_and(|k| k != s.typ) || name.as_ref().is_some_and(|n| n.as_bytes() != s.name) {
                continue;
            }
            rows.push(json!({"path":path,"hash":hash,"name":String::from_utf8_lossy(&s.name),"kind":s.typ,
                "language":language(&abs),"line":s.start_line,"end_line":s.end_line,
                "start":s.start_byte,"end":s.end_byte}));
        }
    }
    Ok(json!({"symbols":rows}))
}

type Splice = (u32, u32, Vec<u8>, bool);

fn spans(abs: &str, source: &str, changes: Vec<Change>) -> Result<Vec<Splice>, String> {
    if source.len() > u32::MAX as usize || changes.is_empty() || source.contains('\0') {
        return Err(format!("unsupported file or empty edit: {abs}"));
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
                    return Err(format!("stale selection: argument in {abs}"));
                }
                edits.push(argument::splice(abs, source, (pos + name.len()) as u32, index, action, &new)?);
            }
            Change::Span { start, end, old, new } => {
                if old.is_empty() || source.get(start as usize..end as usize) != Some(&old) {
                    return Err(format!("stale selection: span mismatch in {abs}"));
                }
                edits.push((start, end, txn::with_line_ending(new.as_bytes(), eol), false));
            }
            Change::Literal { old, new, all } => {
                if old.is_empty() {
                    return Err("empty literal".into());
                }
                let (old, new) = plan::adapt_eol(data, old.as_bytes(), new.as_bytes());
                let before = edits.len();
                for i in memchr::memmem::find_iter(data, &old) {
                    edits.push((i as u32, (i + old.len()) as u32, txn::with_line_ending(&new, eol), false));
                }
                let n = edits.len() - before;
                if n == 0 || (!all && n != 1) {
                    return Err(format!("literal matched {n} sites in {abs}"));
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
                    return Err(format!("ambiguous or unsafe symbol span in {abs}"));
                }
                edits.push((start, end, Vec::new(), true));
            }
        }
    }
    Ok(edits)
}

fn apply(root: &str, targets: Vec<Target>, commit: bool, check: bool) -> Result<Value, String> {
    apply_with_samples(root, targets, commit, check, &[])
}

fn apply_with_samples(
    root: &str,
    targets: Vec<Target>,
    commit: bool,
    check: bool,
    samples: &[&str],
) -> Result<Value, String> {
    if targets.is_empty() {
        return Err("empty batch".into());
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
            return Err(format!("duplicate target: {path}"));
        }
        let label = bstr::enc(path.as_bytes());
        match target {
            Target::Create { content, .. } => {
                txn::require_absent(&abs)?;
                if !commit {
                    preview.extend_from_slice(format!("create {path}\n").as_bytes());
                    preview.extend(diff::unified_diff(&label, b"", content.as_bytes()));
                }
                creates.push((abs.clone(), content.into_bytes()));
                count += 1;
            }
            Target::Edit { hash, changes, .. } => {
                let data = plan::read_source(&abs).map_err(|e| format!("stale selection: {e}"))?;
                if txn::hash_bytes(&data) != hash {
                    return Err(format!("stale selection: {path}"));
                }
                let edits = spans(&abs, std::str::from_utf8(&data).map_err(|_| "expected UTF-8 source")?, changes)?;
                count += edits.len();
                if commit && samples.contains(&path.as_str()) {
                    let new = txn::splice_file(&abs, data.clone(), &edits)?;
                    let diff = diff::unified_diff(&label, &data, &new);
                    let text = String::from_utf8_lossy(&diff);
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
                    let new = txn::splice_file(&abs, data.clone(), &edits)?;
                    preview.extend(diff::unified_diff(&label, &data, &new));
                }
            }
        }
        changed.push(abs);
        paths.push(path);
    }
    let mut verification = Value::Null;
    if commit {
        tx.commit_with_creates(&creates)?;
        if check {
            let mut out = files::Out { stdout: vec![], stderr: vec![] };
            let code = match verify::run_verify(root, verify::Mode::All, &changed, &mut out) {
                Ok(()) => 0,
                Err(files::Exit(c)) => c,
            };
            out.stdout.extend(out.stderr);
            verification = json!({"code":code,"output":String::from_utf8_lossy(&out.stdout)});
        }
    }
    Ok(
        json!({"applied":commit,"paths":paths,"count":count,"diff":String::from_utf8_lossy(&preview),"verification":verification}),
    )
}

fn dispatch() -> Result<Value, String> {
    let envelope: Envelope = serde_json::from_reader(std::io::stdin().lock()).map_err(|e| e.to_string())?;
    if envelope.schema != 1 {
        return Err("unsupported batch schema".into());
    }
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    if !Path::new(&root).join(".git").exists() {
        return Err("run batch from the Git root".into());
    }
    let root = bstr::from_os(root.as_os_str());
    match envelope.request {
        Request::Files { pattern } => {
            let mut paths = walk::Walker::new(&bstr::os(&root))
                .collect()
                .into_iter()
                .filter(|p| files::match_glob(pattern.as_bytes(), p))
                .map(|p| utf8(&p))
                .collect::<Result<Vec<_>, _>>()?;
            paths.sort();
            Ok(json!({"files":paths}))
        }
        Request::Refs { name, include_noncode, syntax, filter } => {
            references(&root, &name, include_noncode, syntax, filter)
        }
        Request::Symbols { path, kind, name, package } => symbols(&root, path, kind, name, package),
        Request::Plan { files } => apply(&root, files, false, false),
        Request::Commit { files, verify } => apply(&root, files, true, verify),
    }
}

pub fn run() -> i32 {
    match std::thread::Builder::new()
        .stack_size(extract::PATCH_STACK)
        .spawn(dispatch)
        .expect("start batch worker")
        .join()
        .expect("batch worker")
    {
        Ok(value) => {
            let code = value["verification"]["code"].as_i64().unwrap_or(0);
            println!("{}", json!({"schema":1,"result":value}));
            code as i32
        }
        Err(message) => {
            let kind = if message.starts_with("stale selection:") || message.starts_with("transaction: hash mismatch") {
                "stale"
            } else {
                "invalid"
            };
            println!("{}", json!({"schema":1,"error":{"kind":kind,"message":message}}));
            1
        }
    }
}
