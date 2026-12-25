//! `rnav inspect NAME ...` and `rnav plan|commit transform [--verify] < edits.json`.
use crate::edit::{plan, txn};
use crate::files::{self, Out};
use crate::ops::{self, ArgAction, Change, Target};
use crate::selection::Filter;
use crate::{bstr, refscmd};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Edit {
    Literal {
        path: String,
        old: String,
        new: String,
        #[serde(default)]
        all: bool,
    },
    Rename {
        name: String,
        new: String,
        role: Option<String>,
        #[serde(default)]
        filter: Filter,
        expect: Option<usize>,
    },
    Argument {
        name: String,
        index: usize,
        action: ArgAction,
        new: Option<String>,
        #[serde(default)]
        filter: Filter,
        expect: Option<usize>,
    },
}

type Groups = BTreeMap<String, (String, Vec<Change>)>;

fn add(groups: &mut Groups, path: String, hash: String, change: Change) -> Result<(), String> {
    let entry = groups.entry(path).or_insert_with(|| (hash.clone(), Vec::new()));
    if entry.0 != hash {
        return Err("source changed during selection".into());
    }
    entry.1.push(change);
    Ok(())
}

fn select(root: &str, groups: &mut Groups, edit: Edit, stderr: &mut Vec<u8>) -> Result<(), String> {
    let rename = matches!(edit, Edit::Rename { .. });
    let (name, mut filter, expect, role, change): (_, _, _, _, Box<dyn Fn(u32) -> Change>) = match edit {
        Edit::Literal { path, old, new, all } => {
            let abs = ops::checked_path(root, &path).map_err(|e| e.message)?;
            let data = plan::read_source(&abs)?;
            return add(groups, path, txn::hash_bytes(&data), Change::Literal { old, new, all });
        }
        Edit::Rename { name, new, role, filter, expect } => {
            if !ops::identifier(&new) {
                return Err("invalid replacement identifier".into());
            }
            let old = name.clone();
            (
                name,
                filter,
                expect,
                role,
                Box::new(move |start| Change::Span {
                    start,
                    end: start + old.len() as u32,
                    old: old.clone(),
                    new: new.clone(),
                }),
            )
        }
        Edit::Argument { name, index, action, new, filter, expect } => {
            let new = match (&action, new) {
                (ArgAction::Drop, None) => String::new(),
                (ArgAction::Replace | ArgAction::Insert, Some(v)) if !v.trim().is_empty() => v,
                _ => return Err("insert/replace require new, drop forbids it".into()),
            };
            let id = name.clone();
            (
                name,
                filter,
                expect,
                Some("call".into()),
                Box::new(move |start| Change::Argument {
                    start,
                    name: id.clone(),
                    index,
                    action: action.clone(),
                    new: new.clone(),
                }),
            )
        }
    };
    if !ops::identifier(&name) {
        return Err("invalid identifier".into());
    }
    filter.normalize(root, root);
    let rows = ops::select_refs(root, &name, false, false, &filter).map_err(|e| e.message)?;
    let mut count = 0;
    let mut declarations = 0;
    for row in &rows {
        if role.as_ref().is_some_and(|r| row.role != r.as_str()) {
            continue;
        }
        let start = u32::try_from(row.start).map_err(|_| "offset overflow")?;
        add(groups, row.path.clone(), row.hash.clone(), change(start))?;
        count += 1;
        if row.is_def() {
            declarations += 1;
        }
    }
    if rename && count > 0 && declarations == 0 {
        stderr.extend_from_slice(
            format!(
                "note: rename of {name} selected {count} uses and no declarations. Check the definition separately.\n"
            )
            .as_bytes(),
        );
    }
    if count == 0 || expect.is_some_and(|n| count != n) {
        return Err(format!(
            "{name}: matched {count}, expected {}",
            expect.map_or("at least one".into(), |n| n.to_string())
        ));
    }
    Ok(())
}

pub fn run_inspect(args: &[Vec<u8>], o: &mut Out) -> i32 {
    if args.is_empty() {
        o.stderr.extend_from_slice(b"rnav inspect: missing NAME (see `rnav help inspect`)\n");
        return 2;
    }
    let mut names = Vec::with_capacity(args.len());
    for arg in args {
        let Ok(name) = std::str::from_utf8(arg) else {
            o.stderr.extend_from_slice(b"rnav inspect: expected UTF-8 identifier\n");
            return 2;
        };
        if !ops::identifier(name) {
            o.stderr.extend_from_slice(format!("rnav inspect: invalid identifier {name:?}\n").as_bytes());
            return 2;
        }
        names.push(name);
    }
    let cwd = match files::getwd() {
        Ok(c) => c,
        Err(e) => {
            o.stderr.extend_from_slice(format!("rnav inspect: {e}\n").as_bytes());
            return 1;
        }
    };
    let root = files::repo_root_str(&crate::pathrules::path_string(&cwd));
    let home = files::home_rnav_dir(&bstr::os(&root));
    let mut found = false;
    for name in names {
        let mut cache = refscmd::Files::default();
        let mut loaded = HashSet::new();
        for h in refscmd::find(&root, &home, name.as_bytes(), &|_| true) {
            found = true;
            if loaded.insert(h.abs.clone()) {
                cache.use_snapshot(&h.abs, &h.data);
            }
            let role = match h.occ.class {
                refs::Class::Code => match refscmd::role(&mut cache, &h, name.as_bytes()) {
                    Ok(r) => r,
                    Err(_) => {
                        o.stderr.extend_from_slice(b"rnav inspect: invalid line\n");
                        return 1;
                    }
                },
                refs::Class::String => "string",
                refs::Class::Comment => "comment",
            };
            let path = match ops::utf8(&h.rel) {
                Ok(p) => p,
                Err(e) => {
                    o.stderr.extend_from_slice(format!("rnav inspect: {e}\n").as_bytes());
                    return 1;
                }
            };
            let line = h.occ.line;
            let src = plan::line_text_at(&h.data, h.occ.byte);
            let mut msg = format!("{path}:{line} [{name} {role}] {}", String::from_utf8_lossy(&src).trim());
            if matches!(role, "def" | "decl") {
                for text in h.data[h.occ.byte..].split(|&b| b == b'\n').skip(1).take(5) {
                    if text.is_empty() {
                        break;
                    }
                    msg.push_str("\n    ");
                    msg.push_str(&String::from_utf8_lossy(text));
                    if text == b"}" {
                        break;
                    }
                }
            }
            msg.push('\n');
            o.stdout.extend_from_slice(msg.as_bytes());
        }
    }
    i32::from(!found)
}

pub fn run_transform(commit: bool, args: &[Vec<u8>], o: &mut Out) -> i32 {
    let verify = commit && args.len() == 1 && args[0] == b"--verify";
    if !args.is_empty() && !verify {
        o.stderr.extend_from_slice(b"usage: rnav plan|commit transform [--verify] < edits.json\n");
        return 2;
    }
    let cwd = match files::getwd() {
        Ok(c) => c,
        Err(e) => {
            o.stderr.extend_from_slice(format!("rnav transform: {e}\n").as_bytes());
            return 1;
        }
    };
    let root = files::repo_root_str(&crate::pathrules::path_string(&cwd));
    let edits: Vec<Edit> = match serde_json::from_reader(std::io::stdin().lock()) {
        Ok(e) => e,
        Err(e) => {
            o.stderr.extend_from_slice(format!("rnav transform: {e}\n").as_bytes());
            return 2;
        }
    };
    let mut groups = Groups::new();
    for edit in edits {
        if let Err(e) = select(&root, &mut groups, edit, &mut o.stderr) {
            o.stderr.extend_from_slice(format!("rnav transform: {e}\n").as_bytes());
            return 1;
        }
    }
    let targets = groups.into_iter().map(|(path, (hash, changes))| Target::Edit { path, hash, changes }).collect();
    let outcome = match ops::apply_targets(&root, targets, commit, verify, &[]) {
        Ok(res) => res,
        Err(e) => {
            o.stderr.extend_from_slice(format!("rnav transform: {e}\n").as_bytes());
            return 1;
        }
    };
    if commit {
        o.stdout.extend_from_slice(
            format!("updated {} site(s) in {} file(s)\n", outcome.count, outcome.paths.len()).as_bytes(),
        );
    } else {
        o.stdout.extend_from_slice(outcome.diff.as_bytes());
    }
    let mut code = 0;
    if let Some(v) = outcome.verification {
        o.stdout.extend_from_slice(v.output.as_bytes());
        code = v.code;
    }
    code
}
