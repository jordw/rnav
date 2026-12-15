//! Short-form lexical search and edits. Selection always precedes mutation.
use super::*;
use argument::Action;
use std::io::Write;

pub const HELP: &str = "rnav NAME [--calls | --defs] [--package DIR] [--receiver ID] [--import PATH]
  [--include-callers] [--expect N] [--json] [--apply]
  --rename NEW | --set-arg N TEXT | --insert-arg N TEXT | --drop-arg N
  --add-param 'name type' --default EXPR | --prepend-param 'name type' --default EXPR
  --drop-param NAME
  With --rename use --doc for attached Go // comments. With parameter edits use
  --replace-body OLD NEW for one literal replacement in the Go function body.
Use rnav query NAME for reserved names. Receiver.Name means Name --receiver Receiver.
Edits preview unless --apply (write then verify).
Indexes start at zero. Go parameters require one simple function. --include-callers
adds imports of --package from the root Go module. All matching is lexical.";

pub fn accepts(raw: &[Vec<u8>]) -> bool {
    let Some(first) = raw.first() else { return false };
    if raw.len() == 2 && matches!(raw[1].as_slice(), b"-h" | b"--help") && crate::front::is_help_subject(first) {
        return false;
    }
    first == b"query"
        || (crate::cmdspec::lookup(first).is_none()
            && !matches!(first.as_slice(), b"version" | b"help")
            && !first.starts_with(b"__")
            && std::str::from_utf8(first)
                .is_ok_and(|s| identifier(s) || s.split_once('.').is_some_and(|(r, n)| identifier(r) && identifier(n))))
}

fn is_def(row: &Value) -> bool {
    matches!(row["role"].as_str(), Some("def" | "decl"))
}

fn parameter(
    root: &str,
    rows: &[Value],
    op: &str,
    value: &str,
    default: Option<String>,
) -> Result<(Action, usize, String), String> {
    let defs: Vec<_> = rows.iter().filter(|r| is_def(r)).collect();
    let err = "expected one simple Go function and direct calls of matching arity";
    if defs.len() != 1 {
        return Err(err.into());
    }
    let def = defs[0];
    let path = def["path"].as_str().unwrap();
    if !path.ends_with(".go") {
        return Err(err.into());
    }
    let abs = checked_path(root, path)?;
    let bytes = plan::read_source(&abs).map_err(|e| e.to_string())?;
    if txn::hash_bytes(&bytes) != def["hash"] {
        return Err("stale declaration".into());
    }
    let src = std::str::from_utf8(&bytes).map_err(|_| err)?;
    let start = def["start"].as_u64().unwrap() as usize;
    if src[..start].rsplit('\n').next().unwrap().trim() != "func" {
        return Err(err.into());
    }
    let end = def["end"].as_u64().unwrap() as usize;
    let open = src.len() - src[end..].trim_start_matches([' ', '\t']).len();
    let layout = parsers::arguments::call_layout(&bytes, open, "go").ok_or(err)?;
    let mut names = Vec::new();
    for range in &layout.args {
        let item = &src[range.clone()];
        let (id, ty) = item.split_once(char::is_whitespace).ok_or(err)?;
        if !identifier(id) || ty.trim().is_empty() || ty.contains("...") {
            return Err(err.into());
        }
        names.push(id);
    }
    let dir = Path::new(path).parent().unwrap();
    let count = names.len();
    for r in rows {
        if is_def(r) {
            continue;
        }
        if r["role"] != "call"
            || r["arguments"].as_array().map(Vec::len) != Some(count)
            || !r["path"].as_str().unwrap().ends_with(".go")
            || (r["import_path"].is_null()
                && (!r["receiver"].is_null() || Path::new(r["path"].as_str().unwrap()).parent() != Some(dir)))
        {
            return Err(err.into());
        }
    }
    if op == "--drop-param" {
        let i = names.iter().position(|&n| n == value && n != "_").ok_or("unknown parameter")?;
        Ok((Action::Drop, i, String::new()))
    } else {
        let (name, ty) = value.split_once(char::is_whitespace).ok_or("expected 'name type'")?;
        if !identifier(name) || names.contains(&name) || ty.trim().is_empty() || ty.contains("...") {
            return Err("invalid or duplicate parameter".into());
        }
        Ok((Action::Insert, if op == "--prepend-param" { 0 } else { count }, default.ok_or("missing --default")?))
    }
}

fn import_path(root: &str, dir: &str) -> Result<String, String> {
    for parent in Path::new(dir).ancestors().filter(|p| !p.as_os_str().is_empty()) {
        if bstr::os(root).join(parent).join("go.mod").exists() {
            return Err("nested Go modules require explicit selectors".into());
        }
    }
    let module =
        std::fs::read_to_string(bstr::os(&checked_path(root, "go.mod")?)).map_err(|_| "expected root go.mod")?;
    let mut path = module
        .lines()
        .find_map(|line| {
            let mut w = line.split_whitespace();
            if w.next() == Some("module") {
                w.next()
            } else {
                None
            }
        })
        .ok_or("missing Go module")?
        .trim_matches('"')
        .to_owned();
    if !dir.is_empty() {
        path.push('/');
        path.push_str(dir)
    }
    Ok(path)
}

fn related(
    root: &str,
    groups: &mut Groups,
    def: &Value,
    new_name: &str,
    body: Option<(&str, &str)>,
) -> Result<(), String> {
    let path = def["path"].as_str().unwrap();
    if !path.ends_with(".go") {
        return Err("expected a Go declaration".into());
    }
    let bytes = plan::read_source(&checked_path(root, path)?).map_err(|e| e.to_string())?;
    let hash = txn::hash_bytes(&bytes);
    if def["hash"] != hash {
        return Err("stale declaration".into());
    }
    let src = std::str::from_utf8(&bytes).map_err(|_| "expected UTF-8")?;
    let start = def["start"].as_u64().unwrap() as usize;
    let mut replace = |pos: usize, old: &str, new: &str| {
        add(
            groups,
            path.into(),
            hash.clone(),
            Change::Span { start: pos as u32, end: (pos + old.len()) as u32, old: old.into(), new: new.into() },
        )
    };
    if let Some((old, new)) = body {
        let range = parsers::go::function_body(&bytes, start).ok_or("no Go function body")?;
        let mut matches = src[range.clone()].match_indices(old);
        let (pos, _) = matches.next().ok_or("no literal match in body")?;
        if matches.next().is_some() {
            return Err("multiple matches in function body".into());
        }
        replace(range.start + pos, old, new)?;
    } else {
        let old = def["name"].as_str().unwrap();
        let mut end = src[..start].rfind('\n').ok_or("no attached // documentation")?;
        let mut found = false;
        for line in src[..end].rsplit('\n') {
            end -= line.len();
            let trimmed = line.trim_start();
            if !trimmed.starts_with("//") || trimmed.starts_with("//go:") || trimmed.starts_with("//line ") {
                break;
            }
            let word = |c: char| c.is_alphanumeric() || c == '_';
            for (i, _) in line.match_indices(old) {
                if !line[..i].ends_with(word) && !line[i + old.len()..].starts_with(word) {
                    replace(end + i, old, new_name)?;
                    found = true;
                }
            }
            end = end.saturating_sub(1);
        }
        if !found {
            return Err("no matching name in attached // documentation".into());
        }
    }
    Ok(())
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
        if !args.iter().any(|s| s == "--defs") {
            hints.push_str(
                "Go function: --add-param 'name type' --default EXPR [--replace-body OLD NEW] or --drop-param NAME\n",
            );
        }
    } else if defs > 1 {
        hints.push_str(
            "Multiple definitions: narrow with --package DIR or use rnav plan rename for individual selection.\n",
        );
    }
    hints
}

fn command(args: &[String]) -> Result<i32, String> {
    let (name, rest) = args.split_first().ok_or(HELP)?;
    if let Some((receiver, method)) = name.split_once('.') {
        if !identifier(receiver) || !identifier(method) {
            return Err(HELP.into());
        }
        let mut expanded = vec![method.to_owned(), "--receiver".into(), receiver.to_owned()];
        expanded.extend_from_slice(rest);
        return command(&expanded);
    }
    if !identifier(name) {
        return Err(HELP.into());
    }
    let cwd = crate::pathrules::path_string(&files::getwd().map_err(|e| e.to_string())?);
    let root = files::repo_root_str(&cwd);
    let (filter, flags) = Filter::parse(&root, &cwd, rest)?;
    let (mut apply_now, mut json_out, mut callers) = (false, false, false);
    let (mut role, mut op, mut value, mut index) = ("", "", "", 0usize);
    let (mut default, mut expect) = (None, None);
    let (mut doc, mut body) = (false, None);
    let mut it = flags.iter();
    while let Some(flag) = it.next() {
        let mut take = || it.next().filter(|s| !s.is_empty() && !s.starts_with("--")).map(String::as_str).ok_or(HELP);
        match flag.as_str() {
            "--doc" => doc = true,
            "--replace-body" if body.is_none() => body = Some((take()?, take()?)),
            "--apply" => apply_now = true,
            "--verify" if flags.iter().any(|f| f == "--apply") => {}
            "--json" => json_out = true,
            "--include-callers" => callers = true,
            "--expect" if expect.is_none() => expect = Some(take()?.parse::<usize>().map_err(|_| HELP)?),
            "--calls" | "--defs" if role.is_empty() => role = flag,
            "--default" if default.is_none() => default = Some(take()?.to_owned()),
            "--rename" | "--add-param" | "--prepend-param" | "--drop-param" if op.is_empty() => {
                op = flag;
                value = take()?;
            }
            "--set-arg" | "--insert-arg" | "--drop-arg" if op.is_empty() => {
                op = flag;
                index = take()?.parse().map_err(|_| HELP)?;
                if op != "--drop-arg" {
                    value = take()?;
                }
            }
            _ => return Err(HELP.into()),
        }
    }
    let param = op.ends_with("-param");
    if (doc && op != "--rename")
        || (body.is_some() && !param)
        || (apply_now && op.is_empty())
        || (default.is_some() && !matches!(op, "--add-param" | "--prepend-param"))
        || (param && !role.is_empty())
        || (op.ends_with("-arg") && role == "--defs")
    {
        return Err(HELP.into());
    }
    if op.ends_with("-arg") {
        role = "--calls"
    }
    if callers && (filter.receiver.is_some() || filter.import_path.is_some() || filter.aliases) {
        return Err("use --include-callers with --package only".into());
    }
    if param && (filter.receiver.is_some() || filter.aliases || filter.import_path.is_some()) {
        return Err("parameter edits require a declaration, use --package and optionally --include-callers".into());
    }
    let package = filter.package.clone();
    let mut result = selected(&root, name, false, true, filter, true)?;
    let rows = result["references"].as_array_mut().unwrap();
    if callers {
        let dir = package.as_deref().ok_or("--include-callers requires --package")?;
        let path = import_path(&root, dir)?;
        let mut imports = Filter::default();
        imports.import_path = Some(path);
        let extra = selected(&root, name, false, true, imports, true)?;
        rows.extend(extra["references"].as_array().unwrap().iter().filter(|r| r["role"] == "call").cloned());
    }
    rows.retain(|r| match role {
        "--calls" => r["role"] == "call",
        "--defs" => is_def(r),
        _ => true,
    });
    let defs = rows.iter().filter(|r| is_def(r)).count();
    let calls = rows.iter().filter(|r| r["role"] == "call").count();
    let count = rows.len();
    if param && !callers && rows.iter().any(|r| !r["import_path"].is_null()) {
        let def = rows.iter().find(|r| is_def(r)).ok_or("missing declaration")?;
        let dir = def["path"].as_str().unwrap().rsplit_once('/').map_or("", |(d, _)| d);
        let path = import_path(&root, dir)?;
        if rows.iter().filter_map(|r| r["import_path"].as_str()).any(|p| p != path) {
            return Err("multiple packages. Specify --package DIR --include-callers".into());
        }
    }
    if expect.is_some_and(|n| n != count) {
        return Err(format!("expected {}, matched {count}", expect.unwrap()));
    }
    if op.is_empty() {
        if json_out {
            println!("{result}")
        } else {
            let mut out = std::io::stdout().lock();
            for row in rows {
                let import = row["import_path"].as_str().map(|s| format!(" [{s}]")).unwrap_or_default();
                if writeln!(
                    out,
                    "{}:{} {}{}  {}",
                    row["path"].as_str().unwrap(),
                    row["line"],
                    row["role"].as_str().unwrap(),
                    import,
                    row["text"].as_str().unwrap().trim()
                )
                .is_err()
                {
                    return Ok(0);
                }
            }
            let _ = writeln!(out, "{count} occurrences, {defs} definitions, {calls} calls");
            let _ = write!(out, "{}", hints(args, defs, calls, count));
        }
        return Ok(i32::from(count == 0));
    }
    if count == 0 {
        return Err("no matching sites".into());
    }
    if op == "--rename" && (!identifier(value) || defs > 1) {
        return Err("invalid name or multiple definitions. Narrow the selection.".into());
    }
    let (action, index, text) = if param {
        parameter(&root, rows, op, value, default)?
    } else {
        (
            match op {
                "--insert-arg" => Action::Insert,
                "--drop-arg" => Action::Drop,
                _ => Action::Replace,
            },
            index,
            value.to_owned(),
        )
    };
    let mut groups = Groups::new();
    if doc || body.is_some() {
        let def = rows.iter().find(|r| is_def(r)).ok_or("no selected declaration")?;
        related(&root, &mut groups, def, value, body)?;
    }
    let mut samples = Vec::new();
    for role in ["def", "call", "ref"] {
        if let Some(row) = rows.iter().find(|r| r["role"] == role) {
            samples.push(row["path"].as_str().unwrap());
        }
    }
    for row in rows.iter() {
        let start = u32::try_from(row["start"].as_u64().unwrap()).map_err(|_| "offset overflow")?;
        let change = if op == "--rename" {
            Change::Span { start, end: start + name.len() as u32, old: name.clone(), new: text.clone() }
        } else {
            Change::Argument {
                start,
                name: name.clone(),
                index,
                action: action.clone(),
                new: if param && is_def(row) && op != "--drop-param" { value.into() } else { text.clone() },
            }
        };
        add(&mut groups, row["path"].as_str().unwrap().into(), row["hash"].as_str().unwrap().into(), change)?;
    }
    let targets = groups.into_iter().map(|(path, (hash, changes))| Target::Edit { path, hash, changes }).collect();
    let mut response = apply_with_samples(&root, targets, apply_now, apply_now, &samples)?;
    response["definitions"] = json!(defs);
    response["calls"] = json!(calls);
    if json_out {
        println!("{response}")
    } else {
        if apply_now {
            println!("Applied {} edits. Sample diff:", response["count"]);
        }
        print!("{}", response["diff"].as_str().unwrap_or_default());
        println!(
            "{count} sites, {defs} definitions, {calls} calls in {} files",
            response["paths"].as_array().unwrap().len()
        );
        if let Some(out) = response["verification"]["output"].as_str() {
            print!("{out}")
        }
    }
    Ok(response["verification"]["code"].as_i64().unwrap_or_default() as i32)
}

pub fn run(raw: &[Vec<u8>]) -> i32 {
    let raw = if raw[0] == b"query" { &raw[1..] } else { raw };
    if raw.iter().any(|v| v == b"--help" || v == b"-h") {
        println!("{HELP}");
        return 0;
    }
    let Ok(args) = raw.iter().cloned().map(String::from_utf8).collect::<Result<Vec<_>, _>>() else { return 2 };
    command(&args).unwrap_or_else(|e| {
        eprintln!("rnav: {e}");
        2
    })
}
