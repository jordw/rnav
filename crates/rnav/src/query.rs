//! Name-first lexical search and single-shot edits (`rnav NAME ...` / `rnav query NAME ...`).
use crate::files::{self, Out};
use crate::ops::{self, ArgAction, Change, Target};
use crate::selection::Filter;
use serde::Serialize;
use std::collections::BTreeMap;

pub fn accepts(raw: &[Vec<u8>]) -> bool {
    let Some(first) = raw.first() else { return false };
    if raw.len() == 2 && matches!(raw[1].as_slice(), b"-h" | b"--help") && crate::front::is_help_subject(first) {
        return false;
    }
    crate::cmdspec::lookup(first).is_none()
        && !matches!(first.as_slice(), b"version" | b"help")
        && !first.starts_with(b"__")
        && std::str::from_utf8(first).is_ok_and(|s| {
            ops::identifier(s) || s.split_once('.').is_some_and(|(r, n)| ops::identifier(r) && ops::identifier(n))
        })
}

#[derive(Serialize)]
struct QueryApplyJson {
    applied: bool,
    paths: Vec<String>,
    count: usize,
    diff: String,
    verification: Option<ops::VerifyOutcome>,
    definitions: usize,
    calls: usize,
}

fn hints(args: &[String], defs: usize, calls: usize, count: usize) -> String {
    if count == 0 || args.iter().any(|s| !s.chars().all(|c| c.is_alphanumeric() || "_./-".contains(c))) {
        return String::new();
    }
    let cmd = format!("rnav query {}", args.join(" "));
    let mut hints = String::new();
    if calls > 0 && (!args.iter().any(|s| s == "--expect") || count == calls) {
        hints.push_str(&format!("Edit calls: {cmd} --set-arg 0 VALUE --apply\n"));
    }
    if defs == 1 {
        hints.push_str(&format!("Rename: {cmd} --rename NEW --apply\n"));
    } else if defs > 1 {
        hints.push_str(
            "Multiple definitions: narrow with --in SCOPE or use rnav plan rename for individual selection.\n",
        );
    }
    hints
}

enum QueryErr {
    Usage(String),
    Fail(String),
}

/// Count primary definitions, excluding Rust `impl` and Swift `extension`
/// blocks that attach methods to an existing type rather than declaring a new one.
fn primary_defs(rows: &[ops::RefRow]) -> usize {
    rows.iter()
        .filter(|r| {
            r.is_def()
                && !((r.language == "rust"
                    && (r.text.starts_with("impl ")
                        || r.text.starts_with("impl<")
                        || r.text.starts_with("unsafe impl ")
                        || r.text.starts_with("unsafe impl<")))
                    || (r.language == "swift" && r.text.starts_with("extension ")))
        })
        .count()
}

fn command(args: &[String], o: &mut Out) -> Result<i32, QueryErr> {
    let (name, rest) = args.split_first().ok_or_else(|| QueryErr::Usage("rnav query: missing NAME".into()))?;
    if let Some((receiver, method)) = name.split_once('.') {
        if !ops::identifier(receiver) || !ops::identifier(method) {
            return Err(QueryErr::Usage(format!("rnav query: invalid identifier {name:?}")));
        }
        let mut expanded = vec![method.to_owned(), "--receiver".into(), receiver.to_owned()];
        expanded.extend_from_slice(rest);
        return command(&expanded, o);
    }
    if !ops::identifier(name) {
        return Err(QueryErr::Usage(format!("rnav query: invalid identifier {name:?}")));
    }
    let cwd = crate::pathrules::path_string(&files::getwd().map_err(|e| QueryErr::Fail(e.to_string()))?);
    let root = files::repo_root_str(&cwd);
    let (filter, flags) = Filter::parse(&root, &cwd, rest).map_err(QueryErr::Usage)?;
    let (mut apply_now, mut json_out) = (false, false);
    let (mut role, mut op, mut value, mut index) = ("", "", "", 0usize);
    let mut expect = None;
    let mut it = flags.iter();
    while let Some(flag) = it.next() {
        let mut take = || {
            it.next()
                .filter(|s| !s.is_empty() && !s.starts_with("--"))
                .map(String::as_str)
                .ok_or_else(|| QueryErr::Usage(format!("rnav query: {flag} needs a value")))
        };
        match flag.as_str() {
            "--apply" => apply_now = true,
            "--verify" if flags.iter().any(|f| f == "--apply") => {}
            "--json" => json_out = true,
            "--expect" if expect.is_none() => {
                expect = Some(
                    take()?
                        .parse::<usize>()
                        .map_err(|_| QueryErr::Usage("rnav query: --expect needs an integer".into()))?,
                );
            }
            "--calls" | "--defs" if role.is_empty() => role = flag,
            "--rename" if op.is_empty() => {
                op = flag;
                value = take()?;
                if !ops::identifier(value) {
                    return Err(QueryErr::Usage(format!("rnav query: invalid identifier {value:?}")));
                }
            }
            "--set-arg" | "--insert-arg" | "--drop-arg" if op.is_empty() => {
                op = flag;
                index = take()?
                    .parse()
                    .map_err(|_| QueryErr::Usage(format!("rnav query: {flag} needs a zero-based index")))?;
                if op != "--drop-arg" {
                    value = take()?;
                }
            }
            _ => return Err(QueryErr::Usage(format!("rnav query: unknown or conflicting flag {flag}"))),
        }
    }
    if (apply_now && op.is_empty()) || (op.ends_with("-arg") && role == "--defs") {
        return Err(QueryErr::Usage("rnav query: invalid flag combination".into()));
    }
    if op.ends_with("-arg") {
        role = "--calls";
    }
    let mut rows = ops::select_refs(&root, name, false, true, &filter).map_err(|e| QueryErr::Fail(e.message))?;
    rows.retain(|r| match role {
        "--calls" => r.role == "call",
        "--defs" => r.is_def(),
        _ => true,
    });
    let defs = rows.iter().filter(|r| r.is_def()).count();
    let calls = rows.iter().filter(|r| r.role == "call").count();
    let count = rows.len();
    if expect.is_some_and(|n| n != count) {
        return Err(QueryErr::Fail(format!("expected {}, matched {count}", expect.unwrap())));
    }
    if op.is_empty() {
        if json_out {
            let body = serde_json::json!({"references": rows});
            o.stdout.extend_from_slice(format!("{body}\n").as_bytes());
        } else {
            for row in &rows {
                o.stdout.extend_from_slice(
                    format!("{}:{} {}  {}\n", row.path, row.line, row.role, row.text.trim()).as_bytes(),
                );
            }
            o.stdout.extend_from_slice(format!("{count} occurrences, {defs} definitions, {calls} calls\n").as_bytes());
            o.stdout.extend_from_slice(hints(args, primary_defs(&rows), calls, count).as_bytes());
        }
        return Ok(i32::from(count == 0));
    }
    if count == 0 {
        return Err(QueryErr::Fail("no matching sites".into()));
    }
    if op == "--rename" && primary_defs(&rows) > 1 {
        return Err(QueryErr::Fail("multiple definitions — narrow with --in SCOPE or use `rnav plan rename`".into()));
    }
    let action = match op {
        "--insert-arg" => ArgAction::Insert,
        "--drop-arg" => ArgAction::Drop,
        _ => ArgAction::Replace,
    };
    let mut groups: BTreeMap<String, (String, Vec<Change>)> = BTreeMap::new();
    let mut samples = Vec::new();
    for want_role in ["def", "call", "ref"] {
        if let Some(row) = rows.iter().find(|r| r.role == want_role) {
            samples.push(row.path.as_str());
        }
    }
    for row in &rows {
        let start = u32::try_from(row.start).map_err(|_| QueryErr::Fail("offset overflow".into()))?;
        let change = if op == "--rename" {
            Change::Span { start, end: start + name.len() as u32, old: name.clone(), new: value.to_owned() }
        } else {
            Change::Argument { start, name: name.clone(), index, action: action.clone(), new: value.to_owned() }
        };
        let entry = groups.entry(row.path.clone()).or_insert_with(|| (row.hash.clone(), Vec::new()));
        if entry.0 != row.hash {
            return Err(QueryErr::Fail("source changed during selection".into()));
        }
        entry.1.push(change);
    }
    let targets = groups.into_iter().map(|(path, (hash, changes))| Target::Edit { path, hash, changes }).collect();
    let outcome =
        ops::apply_targets(&root, targets, apply_now, apply_now, &samples).map_err(|e| QueryErr::Fail(e.message))?;
    let code = outcome.verification.as_ref().map_or(0, |v| v.code);
    if json_out {
        let out = QueryApplyJson {
            applied: outcome.applied,
            paths: outcome.paths,
            count: outcome.count,
            diff: outcome.diff,
            verification: outcome.verification,
            definitions: defs,
            calls,
        };
        o.stdout.extend_from_slice(format!("{}\n", serde_json::to_string(&out).unwrap()).as_bytes());
    } else {
        if apply_now {
            o.stdout.extend_from_slice(format!("Applied {} edits. Sample diff:\n", outcome.count).as_bytes());
        }
        o.stdout.extend_from_slice(outcome.diff.as_bytes());
        o.stdout.extend_from_slice(
            format!("{count} sites, {defs} definitions, {calls} calls in {} files\n", outcome.paths.len()).as_bytes(),
        );
        if let Some(v) = &outcome.verification {
            o.stdout.extend_from_slice(v.output.as_bytes());
        }
    }
    Ok(code)
}

pub fn run(args: &[Vec<u8>], o: &mut Out) -> i32 {
    let Ok(args) = args.iter().cloned().map(String::from_utf8).collect::<Result<Vec<_>, _>>() else {
        o.stderr.extend_from_slice(b"rnav query: expected UTF-8 arguments\n");
        return 2;
    };
    match command(&args, o) {
        Ok(code) => code,
        Err(QueryErr::Usage(msg)) => {
            o.stderr.extend_from_slice(format!("{msg}\n").as_bytes());
            2
        }
        Err(QueryErr::Fail(msg)) => {
            o.stderr.extend_from_slice(format!("rnav: {msg}\n").as_bytes());
            1
        }
    }
}
