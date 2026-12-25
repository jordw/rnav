//! `rnav plan|commit argument NAME --index N (--replace TEXT | --insert TEXT | --drop) [--receiver ID] [--in SCOPE] [--verify]`.
use crate::files::{self, Out};
use crate::ops::{self, ArgAction, Change, Target};
use crate::selection::Filter;
use std::collections::BTreeMap;

enum ArgErr {
    Usage(String),
    Fail(String),
}

fn command(commit: bool, args: &[String], o: &mut Out) -> Result<i32, ArgErr> {
    let cwd = files::getwd().map_err(|e| ArgErr::Fail(e.to_string()))?;
    let cwd = crate::pathrules::path_string(&cwd);
    let root = files::repo_root_str(&cwd);
    let (name, rest) = args.split_first().ok_or_else(|| ArgErr::Usage("rnav argument: missing NAME".into()))?;
    if !ops::identifier(name) {
        return Err(ArgErr::Usage(format!("rnav argument: invalid identifier {name:?}")));
    }
    let (filter, flags) = Filter::parse(&root, &cwd, rest).map_err(ArgErr::Usage)?;
    let mut it = flags.iter();
    let (mut check, mut index, mut op) = (false, None, None);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--index" if index.is_none() => {
                let raw = it.next().ok_or_else(|| ArgErr::Usage("rnav argument: --index needs a value".into()))?;
                index = Some(
                    raw.parse::<usize>()
                        .map_err(|_| ArgErr::Usage("rnav argument: --index needs a zero-based integer".into()))?,
                );
            }
            "--verify" if commit => check = true,
            "--drop" if op.is_none() => op = Some((ArgAction::Drop, String::new())),
            "--replace" | "--insert" if op.is_none() => {
                let action = if a == "--replace" { ArgAction::Replace } else { ArgAction::Insert };
                let val = it
                    .next()
                    .filter(|v| !v.starts_with("--"))
                    .ok_or_else(|| ArgErr::Usage(format!("rnav argument: {a} needs a value")))?;
                op = Some((action, val.clone()));
            }
            _ => return Err(ArgErr::Usage(format!("rnav argument: unknown or conflicting flag {a}"))),
        }
    }
    let index = index.ok_or_else(|| ArgErr::Usage("rnav argument: missing --index".into()))?;
    let (action, new) =
        op.ok_or_else(|| ArgErr::Usage("rnav argument: need one of --replace, --insert, or --drop".into()))?;

    let rows = ops::select_refs(&root, name, false, false, &filter).map_err(|e| ArgErr::Fail(e.message))?;
    let mut groups: BTreeMap<String, (String, Vec<Change>)> = BTreeMap::new();
    for row in rows {
        if row.role != "call" {
            continue;
        }
        let start = u32::try_from(row.start).map_err(|_| ArgErr::Fail("offset overflow".into()))?;
        let entry = groups.entry(row.path).or_insert_with(|| (row.hash, Vec::new()));
        entry.1.push(Change::Argument { start, name: name.clone(), index, action: action.clone(), new: new.clone() });
    }
    let targets =
        groups.into_iter().map(|(path, (hash, changes))| Target::Edit { path, hash, changes }).collect::<Vec<_>>();
    if targets.is_empty() {
        return Err(ArgErr::Fail("no matching calls".into()));
    }
    let outcome = ops::apply_targets(&root, targets, commit, check, &[]).map_err(|e| ArgErr::Fail(e.message))?;
    if !commit {
        o.stdout.extend_from_slice(outcome.diff.as_bytes());
    } else {
        o.stdout.extend_from_slice(
            format!("updated {} argument(s) in {} file(s)\n", outcome.count, outcome.paths.len()).as_bytes(),
        );
    }
    let mut code = 0;
    if let Some(v) = outcome.verification {
        o.stdout.extend_from_slice(v.output.as_bytes());
        code = v.code;
    }
    Ok(code)
}

pub fn run(commit: bool, args: &[Vec<u8>], o: &mut Out) -> i32 {
    let Ok(args) = args.iter().cloned().map(String::from_utf8).collect::<Result<Vec<_>, _>>() else {
        o.stderr.extend_from_slice(b"rnav argument: expected UTF-8 arguments\n");
        return 2;
    };
    match command(commit, &args, o) {
        Ok(code) => code,
        Err(ArgErr::Usage(msg)) => {
            o.stderr.extend_from_slice(format!("{msg}\n").as_bytes());
            2
        }
        Err(ArgErr::Fail(msg)) => {
            o.stderr.extend_from_slice(format!("rnav argument: {msg}\n").as_bytes());
            1
        }
    }
}
