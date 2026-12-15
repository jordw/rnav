use super::{apply, Change, Splice, Target};
use crate::edit::txn;
use crate::{bstr, files, refscmd, selection::Filter};
use std::collections::BTreeMap;

pub(crate) const HELP: &str = "rnav plan|commit argument NAME --index N (--replace TEXT | --insert TEXT | --drop)
  [--receiver NAME] [--package DIR] [--import PATH] [--aliases] [--in SCOPE] [--verify]
Indexes start at zero. Insert before N or append at the argument count.
All matching lexical calls are edited together. Preview with plan before committing.";

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Action {
    Replace,
    Insert,
    Drop,
}

pub(super) fn splice(
    abs: &str,
    src: &str,
    end: u32,
    index: usize,
    action: Action,
    new: &str,
) -> Result<Splice, String> {
    use parsers::arguments::call_layout;
    let err = || format!("unsafe call or invalid argument index {index} in {abs} at byte {end}");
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
    if !matches!(action, Action::Drop) {
        let check = format!("({new})");
        let v = call_layout(check.as_bytes(), 0, &ext).ok_or_else(err)?;
        if v.args.len() != 1 || !v.commas.is_empty() || v.close != check.len() - 1 || new.contains('\0') {
            return Err(err());
        }
    }
    let (range, repl) = match action {
        Action::Replace => (args.get(index).ok_or_else(err)?.clone(), new.to_owned()),
        Action::Insert if index == args.len() => {
            if let Some(last) = args.last() {
                (last.end..last.end, format!("{}{new}", sep(last.start)))
            } else {
                if !src[open + 1..layout.close].trim().is_empty() {
                    return Err(err());
                }
                (open + 1..open + 1, new.to_owned())
            }
        }
        Action::Insert => {
            let at = args.get(index).ok_or_else(err)?.start;
            (at..at, format!("{new}{}", sep(at)))
        }
        Action::Drop => {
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

pub(crate) fn run(commit: bool, args: &[String]) -> i32 {
    match command(commit, args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("rnav argument: {e}");
            1
        }
    }
}

fn command(commit: bool, args: &[String]) -> Result<i32, String> {
    let cwd = files::getwd().map_err(|e| e.to_string())?;
    let cwd = crate::pathrules::path_string(&cwd);
    let root = files::repo_root_str(&cwd);
    let (name, rest) = args.split_first().ok_or(HELP)?;
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') {
        return Err(HELP.into());
    }
    let mut it = rest.iter();
    let (mut check, mut index, mut op, mut scope) = (false, None, None, None);
    let mut filters = Vec::new();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--index" if index.is_none() => index = Some(it.next().ok_or(HELP)?.parse::<usize>().map_err(|_| HELP)?),
            "--verify" if commit => check = true,
            "--in" if scope.is_none() => {
                let value = it.next().filter(|s| !s.is_empty() && !s.starts_with("--")).ok_or(HELP)?;
                scope = Some(files::rebase_arg_from(&root, &cwd, value))
            }
            "--drop" if op.is_none() => op = Some((Action::Drop, String::new())),
            "--replace" | "--insert" if op.is_none() => {
                let action = if a == "--replace" { Action::Replace } else { Action::Insert };
                op = Some((action, it.next().filter(|v| !v.starts_with("--")).ok_or(HELP)?.clone()));
            }
            "--aliases" => filters.push(a.clone()),
            "--import" | "--package" | "--receiver" => {
                filters.push(a.clone());
                filters.push(it.next().ok_or(HELP)?.clone());
            }
            _ => return Err(HELP.into()),
        }
    }
    let index = index.ok_or(HELP)?;
    let (action, new) = op.ok_or(HELP)?;
    let (mut filter, _) = Filter::parse(&root, &cwd, &filters)?;
    let scope = scope.unwrap_or_default();
    let norms = files::scope_norms(&root, &scope);
    let home = files::home_rnav_dir(&bstr::os(&root));
    let mut cache = refscmd::Files::default();
    let mut groups = BTreeMap::new();
    let hits = refscmd::find(&root, &home, name.as_bytes(), &|p| filter.path(p) && files::in_scope(p, &scope, &norms));
    for h in hits {
        if !matches!(h.occ.class, refs::Class::Code) || !filter.accepts(&h, name.as_bytes()) {
            continue;
        }
        let (_, changes) = groups.entry(h.rel.clone()).or_insert_with(|| {
            cache.use_snapshot(&h.abs, &h.data);
            (txn::hash_bytes(&h.data), Vec::new())
        });
        if refscmd::role(&mut cache, &h, name.as_bytes()).map_err(|_| "invalid reference line")? != "call" {
            continue;
        }
        changes.push(Change::Argument {
            start: h.occ.byte as u32,
            name: name.clone(),
            index,
            action: action.clone(),
            new: new.clone(),
        });
    }
    let targets = groups
        .into_iter()
        .filter(|(_, (_, changes))| !changes.is_empty())
        .map(|(path, (hash, changes))| Target::Edit { path, hash, changes })
        .collect::<Vec<_>>();
    if targets.is_empty() {
        return Err("no matching calls".into());
    }
    let result = apply(&root, targets, commit, check)?;
    if !commit {
        print!("{}", result["diff"].as_str().unwrap_or_default());
    } else {
        println!("updated {} argument(s) in {} file(s)", result["count"], result["paths"].as_array().unwrap().len());
    }
    let verification = &result["verification"];
    if let Some(out) = verification["output"].as_str() {
        print!("{out}");
    }
    Ok(verification["code"].as_i64().unwrap_or_default() as i32)
}
