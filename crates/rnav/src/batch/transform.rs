use super::*;
use std::collections::BTreeMap;
pub(crate) mod query;

pub const HELP: &str = r#"rnav inspect NAME ...   show lexical references and nearby declaration source
rnav plan transform < edits.json
rnav commit transform [--verify] < edits.json
Use a JSON array. Paths are repo-relative. All edits address the original source.
[
 {"op":"literal","path":"api.go","old":"Fetch(x int)","new":"Fetch(x int, y int)"},
 {"op":"argument","name":"Fetch","action":"insert","index":1,"new":"0","filter":{"import_path":"example/api"}},
 {"op":"rename","name":"Fetch","new":"Lookup","filter":{"package":"api"},"expect":1}
]
literal requires a unique match unless all:true. rename selects code only, optionally
role: def, call or ref. argument selects calls, action insert/replace/drop, zero-based.
Both accept expect (match count) and filter (receiver, package, import_path, aliases).
Selections are lexical. Verification runs after writing and does not roll back."#;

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
        action: argument::Action,
        new: Option<String>,
        #[serde(default)]
        filter: Filter,
        expect: Option<usize>,
    },
}

fn identifier(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_numeric())
        && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')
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

fn select(root: &str, groups: &mut Groups, edit: Edit) -> Result<(), String> {
    let rename = matches!(edit, Edit::Rename { .. });
    let (name, filter, expect, role, change): (_, _, _, _, Box<dyn Fn(u32) -> Change>) = match edit {
        Edit::Literal { path, old, new, all } => {
            let abs = checked_path(root, &path)?;
            let data = plan::read_source(&abs).map_err(|e| e.to_string())?;
            return add(groups, path, txn::hash_bytes(&data), Change::Literal { old, new, all });
        }
        Edit::Rename { name, new, role, filter, expect } => {
            if !identifier(&new) {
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
                (argument::Action::Drop, None) => String::new(),
                (argument::Action::Replace | argument::Action::Insert, Some(v)) if !v.trim().is_empty() => v,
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
    if !identifier(&name) {
        return Err("invalid identifier".into());
    }
    if filter.receiver.is_some() && filter.import_path.is_some() {
        eprintln!(
            "note: receiver restricts {name} to one spelling. Omit receiver to include all aliases of the import."
        );
    }
    let rows = references(root, &name, false, false, filter)?;
    let mut count = 0;
    let mut declarations = 0;
    for row in rows["references"].as_array().unwrap() {
        if role.as_ref().is_some_and(|r| row["role"] != *r) {
            continue;
        }
        let start = u32::try_from(row["start"].as_u64().unwrap()).map_err(|_| "offset overflow")?;
        add(groups, row["path"].as_str().unwrap().into(), row["hash"].as_str().unwrap().into(), change(start))?;
        count += 1;
        if matches!(row["role"].as_str(), Some("def" | "decl")) {
            declarations += 1;
        }
    }
    if rename && count > 0 && declarations == 0 {
        eprintln!("note: rename of {name} selected {count} uses and no declarations. Check the definition separately.");
    }
    if count == 0 || expect.is_some_and(|n| count != n) {
        return Err(format!(
            "{name}: matched {count}, expected {}",
            expect.map_or("at least one".into(), |n| n.to_string())
        ));
    }
    Ok(())
}

fn command(args: &[Vec<u8>]) -> Result<i32, String> {
    let cwd = files::getwd().map_err(|e| e.to_string())?;
    let root = files::repo_root_str(&crate::pathrules::path_string(&cwd));
    if args[0] == b"inspect" {
        if args.len() < 2 {
            return Err(HELP.into());
        }
        let mut found = false;
        for arg in &args[1..] {
            let name = std::str::from_utf8(arg).map_err(|_| HELP)?;
            if !identifier(name) {
                return Err(HELP.into());
            }
            use std::io::Write;
            let home = files::home_rnav_dir(&bstr::os(&root));
            let mut cache = refscmd::Files::default();
            let mut loaded = HashSet::new();
            let mut imports = Filter::default();
            let mut out = std::io::stdout().lock();
            for h in refscmd::find(&root, &home, name.as_bytes(), &|_| true) {
                found = true;
                if loaded.insert(h.abs.clone()) {
                    cache.use_snapshot(&h.abs, &h.data);
                }
                let role = match h.occ.class {
                    refs::Class::Code => refscmd::role(&mut cache, &h, name.as_bytes()).map_err(|_| "invalid line")?,
                    refs::Class::String => "string",
                    refs::Class::Comment => "comment",
                };
                let path = utf8(&h.rel)?;
                let line = h.occ.line;
                let src = plan::line_text_at(&h.data, h.occ.byte);
                let mut msg = format!("{path}:{line} [{name} {role}] {}", String::from_utf8_lossy(&src).trim());
                if let Some((import, explicit)) = imports.import(&h) {
                    let kind = if *explicit { "explicit" } else { "inferred" };
                    msg.push_str(&format!("  [import {import}, {kind}]"));
                }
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
                if let Err(e) = writeln!(out, "{msg}") {
                    return if e.kind() == std::io::ErrorKind::BrokenPipe { Ok(0) } else { Err(e.to_string()) };
                }
            }
        }
        return Ok(i32::from(!found));
    }
    let commit = args[0] == b"commit";
    let verify = commit && args.len() == 3 && args[2] == b"--verify";
    if args.len() != 2 && !verify {
        return Err(HELP.into());
    }
    let edits: Vec<Edit> = serde_json::from_reader(std::io::stdin().lock()).map_err(|e| e.to_string())?;
    let mut groups = Groups::new();
    for edit in edits {
        select(&root, &mut groups, edit)?
    }
    let targets = groups.into_iter().map(|(path, (hash, changes))| Target::Edit { path, hash, changes }).collect();
    let result = apply(&root, targets, commit, verify)?;
    if commit {
        println!("updated {} site(s) in {} file(s)", result["count"], result["paths"].as_array().unwrap().len())
    } else {
        print!("{}", result["diff"].as_str().unwrap_or_default())
    }
    let v = &result["verification"];
    if let Some(out) = v["output"].as_str() {
        print!("{out}")
    }
    Ok(v["code"].as_i64().unwrap_or_default() as i32)
}

pub fn run(args: &[Vec<u8>]) -> i32 {
    command(args).unwrap_or_else(|e| {
        eprintln!("rnav: {e}");
        2
    })
}
