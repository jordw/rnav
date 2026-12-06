//! `plan set` / `commit set` (internal/dispatch/set.go, internal/plan/set.go):
//! one JSON or YAML value set, inserted or deleted by path, as a one-hunk
//! plan through the same hash-guarded transaction as every other edit.
//! A child of `cmd` so it shares its helpers (flags, loadArg, the commit
//! tail) without widening their visibility.

use super::*;
use crate::gocompat::is_space;
use crate::structedit::{self, Op, SetResult};

const SET_USAGE: &str = "usage: {} set <file> <path> <value> [--string] [--create] | set <file> <path> --delete   (value also via --value <text|@file|@->)";

fn usage(cmd: &str) -> String {
    SET_USAGE.replace("{}", &format!("rnav {cmd}"))
}

/// checkCmdFlags for "plan set" / "commit set" (dashArgs: a lone "-x" is a
/// positional, set's value may be "-5"; only "--x" is checked).
fn check_set_flags(cmd: &str, args: &[Arg]) {
    let values: &[&str] = &["--value"];
    let bools: &[&str] = if cmd == "commit" {
        &["--string", "--create", "--delete", "--verify"]
    } else {
        &["--string", "--create", "--delete"]
    };
    let isin = |a: &[u8], set: &[&str]| set.iter().any(|s| s.as_bytes() == a);
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_slice();
        if a == b"--" {
            return;
        } else if isin(a, values) {
            i += 1;
        } else if isin(a, bools) || (a.starts_with(b"--verify=") && isin(b"--verify", bools)) || !a.starts_with(b"--")
        // dashArgs: "-5" is a value
        {
        } else if a.len() > 1 && a[0] == b'-' {
            let known: Vec<&str> = values.iter().chain(bools.iter()).copied().collect();
            eout!("rnav {cmd} set: unknown flag {} (accepts {})\n", quote(a), known.join(", "));
            exit(2);
        }
        i += 1;
    }
}

/// runSet: `plan set` (apply false: print the diff) and `commit set`.
pub(super) fn run_set(cmd: &str, args: &[Arg], apply: bool) {
    check_set_flags(cmd, args);
    // takeVerify (cmd.rs): strips the --verify spellings and records the mode
    // that after_commit's run_verify uses; an unknown --verify=… exits 2.
    let args = super::take_verify(args);
    let has_value_flag = args.iter().any(|a| a == b"--value");
    let (args, value_flag) = take_flag_value(&args, "--value");
    let (args, as_string) = take_flag(&args, "--string");
    let (args, del) = take_flag(&args, "--delete");
    let (args, create) = take_flag(&args, "--create");
    let mut pos: Vec<Arg> = Vec::new();
    if let Some(i) = args.iter().position(|a| a == b"set") {
        pos.extend_from_slice(&args[..i]);
        pos.extend_from_slice(&args[i + 1..]);
    }
    for a in &pos {
        if a.starts_with(b"--") {
            err(&[format!("rnav {cmd} set: unknown flag ").as_bytes(), a, b"\n", usage(cmd).as_bytes(), b"\n"].concat());
            exit(2);
        }
    }
    if pos.len() < 2 || pos.len() > 3 {
        if pos.len() > 3 {
            eout!(
                "rnav {cmd} set: {} arguments after set, want <file> <path> [<value>] — quote a value with spaces\n",
                pos.len()
            );
        }
        eout!("{}\n", usage(cmd));
        exit(2);
    }
    let (file, path) = (pos[0].clone(), pos[1].clone());
    let mut value = Vec::new();
    let mut has_value = false;
    if pos.len() == 3 && has_value_flag {
        eout!("rnav {cmd} set: value given twice (positional and --value)\n");
        exit(2);
    } else if pos.len() == 3 {
        value = set_value(cmd, "<value>", &pos[2]);
        has_value = true;
    } else if has_value_flag {
        value = set_value(cmd, "--value", &value_flag);
        has_value = true;
    }
    if del == has_value {
        if del {
            eout!("rnav {cmd} set: --delete takes no value\n");
        } else {
            eout!("rnav {cmd} set: missing <value> (or --delete)\n");
        }
        eout!("{}\n", usage(cmd));
        exit(2);
    }

    let root = must_wd(cmd);
    let abs = resolve_file(&root, &s(&file));
    let op = Op { path, value, string: as_string, delete: del, create };
    let (pl, r) = match plan_set(&root, &abs, &op) {
        Ok(x) => x,
        Err(e) => {
            err(&[format!("rnav {cmd} set: ").as_bytes(), &file, b": ", &e, b"\n"].concat());
            exit(1);
        }
    };
    let addr = [file.as_slice(), b" ", &r.path].concat();
    if r.text == r.old {
        err(&[
            b"unchanged: ".as_slice(),
            &addr,
            b" is already ",
            &set_excerpt(&r.text),
            " — nothing to write\n".as_bytes(),
        ]
        .concat());
        return;
    }
    let what = describe_set(&r);
    if !apply {
        out(pl.diffs.get(&abs).map(Vec::as_slice).unwrap_or_default());
        err(&[
            b"\nplan set ".as_slice(),
            &addr,
            " — ".as_bytes(),
            &what,
            b". Apply: same command with `commit` in place of `plan` (add --verify)\n",
        ]
        .concat());
        return;
    }
    let before = snapshot(&pl);
    apply_or_exit(&pl, "file moved? re-plan");
    err(&[b"set ".as_slice(), &addr, " — ".as_bytes(), &what, b"\n"].concat());
    after_commit(&root, &before);
}

/// plan.Set: the set compiled into a one-hunk plan, with its diff preview.
fn plan_set(root: &str, file: &str, op: &Op) -> Result<(Plan, SetResult), Vec<u8>> {
    let data = plan::read_source(file).map_err(|e| crate::bstr::dec(&e).into_owned())?;
    let fh = txn::hash_bytes(&data);
    let r = structedit::set(&data, structedit::format_for(file, &data), op).map_err(|e| e.text())?;
    let h = plan::Hunk {
        id: 0,
        file: file.to_string(),
        offset: r.start,
        len: r.end - r.start,
        repl: r.text.clone(),
        file_hash: fh,
        line: plan::line_at(&data, r.start),
        text: plan::line_text_at(&data, r.start),
        close_gap: false,
    };
    let mut pl = Plan { hunks: vec![h], ..Default::default() };
    pl.diffs.insert(file.to_string(), diff::unified_diff(&plan::rel_path(file, root), &data, &r.apply(&data)));
    Ok((pl, r))
}

/// setValue: an @file / @- value loses the one trailing newline a heredoc
/// or editor adds.
fn set_value(cmd: &str, flag: &str, v: &[u8]) -> Vec<u8> {
    let mut out = load_arg(cmd, flag, v);
    if v.starts_with(b"@") && !v.starts_with(b"@@") {
        if out.ends_with(b"\n") {
            out.pop();
        }
        if out.ends_with(b"\r") {
            out.pop();
        }
    }
    out
}

fn describe_set(r: &SetResult) -> Vec<u8> {
    match r.action {
        "insert" => {
            let i = r.text.iter().position(|c| !b", \n".contains(c)).unwrap_or(r.text.len());
            [b"inserted ".as_slice(), &set_excerpt(&r.text[i..])].concat()
        }
        "delete" => [b"deleted ".as_slice(), &set_excerpt(&r.old)].concat(),
        _ => [set_excerpt(&r.old), " → ".as_bytes().to_vec(), set_excerpt(&r.text)].concat(),
    }
}

/// strings.Fields over bytes (invalid UTF-8 is never space).
fn fields(s: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut i = 0;
    while i < s.len() {
        let (r, w) = decode_rune(&s[i..]);
        let sp = r.is_some_and(is_space);
        match (sp, start) {
            (true, Some(st)) => {
                out.push(&s[st..i]);
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
        i += w;
    }
    if let Some(st) = start {
        out.push(&s[st..]);
    }
    out
}

/// setExcerpt: a value's text on one line, capped at 60 bytes.
fn set_excerpt(s: &[u8]) -> Vec<u8> {
    let mut s = fields(s).join(b" ".as_slice());
    if s.len() > 60 {
        s.truncate(57);
        s.extend_from_slice("…".as_bytes());
    }
    if s.is_empty() {
        return b"(empty)".to_vec();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpts() {
        assert_eq!(set_excerpt(b"  a \n\t b  "), b"a b");
        assert_eq!(set_excerpt(b""), b"(empty)");
        assert_eq!(set_excerpt("a\u{a0}b".as_bytes()), b"a b");
        assert_eq!(fields(b"x\xffy z"), vec![b"x\xffy".as_slice(), b"z"]);
        assert_eq!(set_excerpt(&[b'x'; 70]), [vec![b'x'; 57], "…".as_bytes().to_vec()].concat());
    }

    /// internal/plan set_test.go: TestSetPlanAndApply and TestSetPlanHashGuard.
    #[test]
    fn set_plan_apply_and_hash_guard() {
        let s = txn::go_tests::Scratch::new("set");
        let file = s.file("deploy.yml", b"on:\n  push:\n    branches: [main]  # keep\n");
        let op = Op {
            path: b"on.push.branches".to_vec(),
            value: b"[master]".to_vec(),
            string: false,
            delete: false,
            create: false,
        };
        let (pl, r) = plan_set(&s.0, &file, &op).unwrap();
        assert_eq!((r.action, r.old.as_slice()), ("replace", &b"[main]"[..]));
        let d = String::from_utf8(pl.diffs[&file].clone()).unwrap();
        assert!(d.contains("--- a/deploy.yml") && d.contains("+    branches: [master]  # keep"), "{d}");
        assert_eq!(pl.apply().unwrap(), 1);
        assert_eq!(std::fs::read(&file).unwrap(), b"on:\n  push:\n    branches: [master]  # keep\n");

        let json = s.file("cf.json", br#"{"a": 1}"#);
        let op = Op { path: b"a".to_vec(), value: b"2".to_vec(), string: false, delete: false, create: false };
        let (pl, _) = plan_set(&s.0, &json, &op).unwrap();
        std::fs::write(&json, br#"{"a": 1, "b": 2}"#).unwrap();
        assert!(pl.apply().is_err(), "Apply succeeded on a file that moved under the plan");
    }
}
