//! `rnav orient` and `rnav focus`, on the symbol store (symstore.rs) and the
//! shared index.
//!
//! Stdout, stderr and exit code are byte-identical to the goldens;
//! harness/orient-focus* and scripts/rs-ci-diff check it. Arguments and
//! paths are `bstr`-encoded Strings: compared with symbol names and printed
//! as their raw bytes (`gw!`, `die`). A host where no big-stack thread can
//! start gets an error (exit 2).

use crate::files::{self, home_rnav_dir, rel_path, Exit, Out};
use crate::pathrules::{self, OS};
use crate::signature;
use crate::symstore::{self, Error, Store, SymbolInfo};
use crate::tabwriter::TabWriter;
use crate::textutil::{atoi, quote, to_lower};
use std::io::Write as _;

type R<T> = Result<T, Exit>;

/// `msg` holds `bstr`-encoded paths and arguments among plain text: their
/// raw bytes go out.
fn die(o: &mut Out, msg: impl AsRef<str>, code: i32) -> Exit {
    crate::bstr::put(&mut o.stderr, msg.as_ref());
    Exit(code)
}

/// write! of text holding `bstr`-encoded paths: their raw bytes go out.
macro_rules! gw {
    ($o:expr, $($t:tt)*) => {
        crate::bstr::put(&mut $o, &format!($($t)*))
    };
}

/// An argument's (or path's) raw bytes.
fn b(s: &str) -> std::borrow::Cow<'_, [u8]> {
    crate::bstr::dec(s)
}

/// Runs `orient` or `focus` (`which`) and returns its exit code.
pub fn run(which: &'static str, args: Vec<Vec<u8>>, o: &mut Out) -> i32 {
    let args: Vec<String> = args.iter().map(|a| crate::bstr::enc(a)).collect();
    let r = match which {
        "orient" => run_orient(&args, o),
        _ => run_focus(&args, o),
    };
    match r {
        Ok(()) => 0,
        Err(Exit(c)) => c,
    }
}

// ------------------------------------------------------------ arg helpers

/// Rejects an unknown flag (exit 2): `values` take a value, `bools` none;
/// checking stops at `--`.
fn check_flags(cmd: &str, args: &[String], values: &[&str], bools: &[&str], o: &mut Out) -> R<()> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            return Ok(());
        } else if values.contains(&a) {
            i += 1;
        } else if bools.contains(&a) {
        } else if a.len() > 1 && a.as_bytes()[0] == b'-' {
            let known: Vec<&str> = values.iter().chain(bools.iter()).copied().collect();
            return Err(die(
                o,
                format!("rnav {cmd}: unknown flag {} (accepts {})\n", quote(&b(a)), known.join(", ")),
                2,
            ));
        }
        i += 1;
    }
    Ok(())
}

/// Splits off every `flag <value>` pair: (the other args, the values).
fn take_flag_values(args: &[String], flag: &str) -> (Vec<String>, Vec<String>) {
    let (mut rest, mut vals) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag && i + 1 < args.len() {
            vals.push(args[i + 1].clone());
            i += 2;
            continue;
        }
        rest.push(args[i].clone());
        i += 1;
    }
    (rest, vals)
}

/// The working directory as os.Getwd reports it (pathrules::getwd),
/// `bstr`-encoded.
fn getwd() -> std::io::Result<String> {
    Ok(pathrules::path_string(&files::getwd()?))
}

/// (repo root, working directory), or exit 1 when the cwd is unreadable.
fn must_wd(cmd: &str, o: &mut Out) -> R<(String, String)> {
    match getwd() {
        Ok(c) => Ok((files::repo_root_str(&c), c)),
        Err(e) => Err(die(o, format!("rnav {cmd}: getwd: {}\n", e), 1)),
    }
}

/// Splits an address at the colon ending the file part, stepping over a
/// drive letter.
fn cut_addr(s: &str) -> (&str, &str, bool) {
    match files::cut_addr(s) {
        Some((f, r)) => (f, r, true),
        None => (s, "", false),
    }
}

/// Rebases a path argument from the cwd onto `root` (reading the cwd each
/// time).
fn rebase_arg(root: &str, arg: &str) -> String {
    if arg.is_empty() {
        return String::new();
    }
    match getwd() {
        Ok(cwd) => files::rebase_arg_from(root, &cwd, arg),
        Err(_) => arg.to_string(),
    }
}

fn chdir_root(cmd: &str, root: &str, o: &mut Out) -> R<()> {
    std::env::set_current_dir(crate::bstr::os(root))
        .map_err(|e| die(o, format!("rnav {cmd}: {}\n", symstore::path_error("chdir", root, &e)), 1))
}

/// Whether a symbol's file is in `scope`: `norms` is `files::scope_norms`.
fn in_scope(file: &str, root: &str, scope: &str, norms: &std::collections::HashMap<String, String>) -> bool {
    files::in_scope(&rel_path(file, root), scope, norms)
}

/// Whether `r` matches the glob `pattern`.
fn match_glob(pattern: &str, r: &str) -> bool {
    files::match_glob(&b(pattern), r)
}

/// `receiver.name`, or `name`.
fn display_name(s: &SymbolInfo) -> Vec<u8> {
    if s.receiver.is_empty() {
        return s.name.clone();
    }
    [&s.receiver[..], b".", &s.name[..]].concat()
}

/// file:name as one shell word.
fn shell_addr(file: &str, name: &[u8]) -> Vec<u8> {
    let addr = [&b(file)[..], b":", name].concat();
    let plain = addr.iter().all(|&c| {
        c == b'_' || c == b'-' || c == b'.' || c == b'/' || c == b':' || c == b'@' || c.is_ascii_alphanumeric()
    });
    if plain {
        return addr;
    }
    let mut q = vec![b'\''];
    for &c in &addr {
        if c == b'\'' {
            q.extend_from_slice(b"'\\''");
        } else {
            q.push(c);
        }
    }
    q.push(b'\'');
    q
}

/// files::normalize_root, as a String.
fn normalize_root(root: &str) -> String {
    pathrules::path_string(&files::normalize_root(&crate::bstr::os(root)))
}

/// The symbol store for `root`, its index brought up to date first.
fn open_store(root: &str) -> Store {
    let od_root = normalize_root(root);
    let rnav_dir = home_rnav_dir(&crate::bstr::os(&od_root));
    crate::index::ensure_fresh(&crate::bstr::os(root), &rnav_dir);
    Store::new(od_root, rnav_dir)
}

// ----------------------------------------------------------------- orient

const ORIENT_VALUES: &[&str] = &["--grep", "--glob", "--in", "--lang", "--kind"];
const ORIENT_BOOLS: &[&str] = &["--address", "--ballot"];

/// Whether a symbol is test code, by its name or its file's path.
fn is_testish(s: &SymbolInfo) -> bool {
    let n = &s.name;
    if n.starts_with(b"Test") || n.starts_with(b"Benchmark") || n.starts_with(b"Example") || n.starts_with(b"test") {
        return true;
    }
    let base = to_lower(&b(&path_base_file(&s.file)));
    symstore::contains(&base, b"_test.")
        || symstore::contains(&base, b".test.")
        || base.starts_with(b"test_")
        || s.file.contains("/test/")
        || s.file.contains("/tests/")
}

/// The last element of a path, as filepath.Base.
fn path_base_file(p: &str) -> String {
    OS.base(p)
}

pub fn run_orient(args: &[String], o: &mut Out) -> R<()> {
    check_flags("orient", args, ORIENT_VALUES, ORIENT_BOOLS, o)?;
    let (mut address, mut ballot) = (false, false);
    let mut pos = String::new();
    let (mut grep, mut kind, mut lang, mut glob) = (String::new(), String::new(), String::new(), String::new());
    let mut scope_args: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--address" => address = true,
            "--ballot" => ballot = true,
            "--grep" | "--kind" | "--lang" | "--glob" | "--in" => {
                if i + 1 >= args.len() {
                    return Err(die(o, format!("rnav orient: {a} needs a value\n"), 2));
                }
                let v = args[i + 1].clone();
                match a {
                    "--in" => {
                        scope_args.push(a.to_string());
                        scope_args.push(v);
                    }
                    "--grep" => grep = v,
                    "--kind" => kind = v,
                    "--lang" => lang = v,
                    _ => glob = v,
                }
                i += 1;
            }
            _ if a.starts_with('-') => {
                return Err(die(
                    o,
                    format!(
                        "rnav orient: unknown flag {} (accepts --grep <re>, --kind <k>, --lang <id>, --glob <pat>, --in <scope>, --address, --ballot)\n",
                        quote(&b(a))
                    ),
                    2,
                ));
            }
            _ if pos.is_empty() => pos = a.to_string(),
            _ => {}
        }
        i += 1;
    }
    let name_re = if grep.is_empty() {
        None
    } else {
        match crate::regexutil::compile_bytes(&b(&grep)) {
            Ok(r) => Some(r),
            Err(e) => {
                o.stderr.extend_from_slice(b"rnav orient: --grep: ");
                o.stderr.extend_from_slice(&e);
                o.stderr.push(b'\n');
                return Err(Exit(2));
            }
        }
    };
    let glob = OS.from_user(&glob); // matched against slash paths
    let filtered =
        name_re.is_some() || !kind.is_empty() || !lang.is_empty() || !glob.is_empty() || !scope_args.is_empty();

    let (root, _cwd) = must_wd("orient", o)?;
    // Scope: repeatable --in, each a comma list, rebased.
    let (_, vals) = take_flag_values(&scope_args, "--in");
    let mut scopes = Vec::new();
    for v in vals {
        for s in v.split(',') {
            let s = std::str::from_utf8(crate::textutil::trim_space(s.as_bytes())).unwrap_or(s);
            if !s.is_empty() {
                scopes.push(rebase_arg(&root, s));
            }
        }
    }
    let scope = scopes.join(",");
    if address {
        pos = rebase_arg(&root, &pos);
    }
    chdir_root("orient", &root, o)?;
    let od = open_store(&root);
    let norms = files::scope_norms(&root, &scope);

    if address {
        if pos.is_empty() {
            return Err(die(o, "rnav orient --address: needs a target (symbol | file:symbol)\n", 2));
        }
        return resolve_address(&od, &root, &pos, o);
    }

    let mut syms = if !pos.is_empty() && filtered {
        od.search_symbols(&b(&pos), i32::MAX as usize)
    } else if !pos.is_empty() {
        od.search_symbols(&b(&pos), 50)
    } else {
        od.all_symbols()
    };
    if filtered {
        syms.retain(|s| {
            let r = rel_path(&s.file, &root);
            if let Some(re) = &name_re {
                if !re.is_match(&s.name) {
                    return false;
                }
            }
            if !kind.is_empty() && !symstore::equal_fold(s.typ.as_bytes(), &b(&kind)) {
                return false;
            }
            if !lang.is_empty() && !symstore::lang_is(&s.file, &b(&lang)) {
                return false;
            }
            if !glob.is_empty() && !match_glob(&glob, &r) {
                return false;
            }
            if !scope.is_empty() && !in_scope(&s.file, &root, &scope, &norms) {
                return false;
            }
            true
        });
    }
    let pb = &*b(&pos);
    syms.sort_by(|a, b| {
        use std::cmp::Ordering;
        if !pb.is_empty() {
            let (ea, eb) = (a.name == pb, b.name == pb);
            if ea != eb {
                return if ea { Ordering::Less } else { Ordering::Greater };
            }
            let (ta, tb) = (is_testish(a), is_testish(b));
            if ta != tb {
                return if ta { Ordering::Greater } else { Ordering::Less };
            }
            // Spans as wrapping uint32 differences.
            let sa = a.end_line.wrapping_sub(a.start_line);
            let sb = b.end_line.wrapping_sub(b.start_line);
            if sa != sb {
                return sb.cmp(&sa);
            }
        }
        crate::bstr::cmp(&a.file, &b.file).then(a.start_line.cmp(&b.start_line))
    });
    let mut tw = TabWriter::new();
    for (i, s) in syms.iter().enumerate() {
        let mut line = Vec::new();
        if ballot {
            let _ = write!(line, "[{i}]\t");
        }
        line.extend_from_slice(s.typ.as_bytes());
        line.push(b'\t');
        line.extend_from_slice(&display_name(s));
        gw!(line, "\t{}:{}\n", rel_path(&s.file, &root), s.start_line);
        tw.write(&line);
    }
    o.stdout.extend_from_slice(&tw.finish());
    let _ = write!(o.stderr, "\n{} symbols\n", syms.len());
    Ok(())
}

/// `orient --address`: the address of `target`, or the candidates.
fn resolve_address(od: &Store, root: &str, target: &str, o: &mut Out) -> R<()> {
    use std::collections::HashMap;
    let all = od.all_symbols();
    let mut name_count: HashMap<&[u8], usize> = HashMap::new();
    let mut qual_count: HashMap<Vec<u8>, usize> = HashMap::new();
    for s in &all {
        *name_count.entry(&s.name).or_default() += 1;
        if !s.receiver.is_empty() {
            *qual_count.entry(display_name(s)).or_default() += 1;
        }
    }
    let (want_file, want_name) = match target.rfind(':') {
        Some(i) => (&target[..i], &target[i + 1..]),
        None => ("", target),
    };
    let matches: Vec<&SymbolInfo> = all
        .iter()
        .filter(|s| *s.name == *b(want_name) && (want_file.is_empty() || b(&s.file).ends_with(&b(want_file))))
        .collect();
    if matches.is_empty() {
        return Err(die(o, format!("rnav orient --address: no symbol {}\n", quote(&b(target))), 1));
    }
    for s in &matches {
        if name_count.get(&s.name[..]) == Some(&1) {
            o.stdout.extend_from_slice(&s.name);
        } else if !s.receiver.is_empty() && qual_count.get(&display_name(s)) == Some(&1) {
            o.stdout.extend_from_slice(&display_name(s));
        } else {
            crate::bstr::put(&mut o.stdout, &rel_path(&s.file, root));
            o.stdout.push(b':');
            o.stdout.extend_from_slice(&s.name);
        }
        o.stdout.push(b'\n');
    }
    if matches.len() > 1 {
        let _ = write!(
            o.stderr,
            "\n{} symbols named {} — handles above disambiguate\n",
            matches.len(),
            quote(&b(want_name))
        );
    }
    Ok(())
}

// ------------------------------------------------------------------ focus

const OUTLINE_FLOOR: i64 = 100;

pub fn run_focus(args: &[String], o: &mut Out) -> R<()> {
    check_flags("focus", args, &["--pad"], &[], o)?;
    let (args, pads) = take_flag_values(args, "--pad");
    let pad_str = pads.last().cloned().unwrap_or_default();
    let mut pad: i64 = 0;
    if !pad_str.is_empty() {
        match atoi(&pad_str) {
            Some(n) if n >= 0 => pad = n,
            _ => {
                return Err(die(
                    o,
                    format!("rnav focus: --pad wants a non-negative line count, got {}\n", quote(&b(&pad_str))),
                    2,
                ))
            }
        }
    }
    let mut targets = Vec::new();
    for a in &args {
        if a.starts_with('-') {
            return Err(die(o, format!("rnav focus: unknown flag {} (focus takes one or more targets: file | file:symbol | file:a-b | file:Sym1-Sym2 | symbol | container:member, plus --pad N)\n", quote(&b(a))), 2));
        }
        targets.push(a.clone());
    }
    if targets.is_empty() {
        return Err(die(
            o,
            "rnav focus: needs a target (file | file:symbol | file:a-b | file:Sym1-Sym2 | symbol | container:member)\n",
            2,
        ));
    }
    let (root, _) = must_wd("focus", o)?;
    for t in targets.iter_mut() {
        *t = rebase_arg(&root, t);
    }
    chdir_root("focus", &root, o)?;
    let od = open_store(&root);
    let mut failed = 0;
    for (i, t) in targets.iter().enumerate() {
        if i > 0 {
            o.stdout.push(b'\n');
        }
        if !focus_target(&od, &root, t, pad, o)? {
            failed += 1;
        }
    }
    if failed > 0 {
        if targets.len() > 1 {
            let _ = writeln!(o.stderr, "rnav focus: {} of {} targets failed to resolve", failed, targets.len());
        }
        return Err(Exit(1));
    }
    Ok(())
}

fn is_regular_or_other(p: &str) -> Option<bool> {
    // os.Stat: Some(is_dir) when it exists.
    std::fs::metadata(crate::bstr::os(p)).ok().map(|m| m.is_dir())
}

/// strconv.Atoi(s) succeeds (a line range's halves).
fn atoi_ok(s: &str) -> bool {
    atoi(s).is_some()
}

fn is_line_number(s: &str) -> bool {
    atoi(s).is_some_and(|n| n > 0)
}

fn is_line_range(s: &str) -> bool {
    match s.split_once('-') {
        Some((a, b)) => atoi_ok(a) && atoi_ok(b),
        None => false,
    }
}

/// A line range `a-b` (already validated).
fn parse_line_range(s: &str) -> (i64, i64) {
    let (a, b) = s.split_once('-').unwrap_or((s, ""));
    (atoi(a).unwrap_or(0), atoi(b).unwrap_or(0))
}

/// Widens lo..hi by `n` lines each way, lo at least 1.
fn pad_span(lo: i64, hi: i64, n: i64) -> (i64, i64) {
    let lo = lo.wrapping_sub(n).max(1);
    (lo, hi.wrapping_add(n))
}

fn ambiguity_ballot(err: &Error, root: &str) -> Option<Vec<u8>> {
    let Error::Ambiguous { name, candidates } = err else { return None };
    let mut b = format!("rnav focus: {} has {} definitions — pick one:\n", quote(name), candidates.len()).into_bytes();
    for c in candidates {
        gw!(b, "  rnav focus {}:", rel_path(&c.file, root));
        b.extend_from_slice(&c.name);
        let _ = writeln!(b, "    # {}, line {}", c.typ, c.start_line);
    }
    Some(b)
}

/// Focuses one target. Ok(false) when the target did not resolve; Err for
/// an immediate exit inside a target (a file read failing mid-render).
fn focus_target(od: &Store, root: &str, target: &str, pad: i64, o: &mut Out) -> R<bool> {
    let (file, rest, has_colon) = cut_addr(target);
    if !has_colon {
        if is_regular_or_other(target) == Some(false) {
            focus_outline(od, target, o)?;
            return Ok(true);
        }
        return match od.resolve_symbol(&b(target)) {
            Ok(sym) => {
                print_symbol(&sym, root, pad, o)?;
                Ok(true)
            }
            Err(e) => {
                match ambiguity_ballot(&e, root) {
                    Some(b) => o.stderr.extend_from_slice(&b),
                    None => {
                        o.stderr.extend_from_slice(b"rnav focus: ");
                        o.stderr.extend_from_slice(&e.text(&od.root));
                        o.stderr.push(b'\n');
                    }
                }
                Ok(false)
            }
        };
    }
    if is_line_number(rest) {
        let n = atoi(rest).unwrap();
        if let Some(s) = enclosing_symbol(od, file, n) {
            if (s.end_line as i64) - (s.start_line as i64) < 120 {
                print_symbol(&s, root, pad, o)?;
                return Ok(true);
            }
        }
        let t = format!("{}:{}-{}", file, n.wrapping_sub(10).max(1), n.wrapping_add(10));
        return focus_target(od, root, &t, pad, o);
    }
    if is_line_range(rest) {
        let (lo, hi) = parse_line_range(rest);
        let (lo, hi) = pad_span(lo, hi, pad);
        gw!(o.stdout, "{file}:{lo}-{hi}\n");
        focus_lines(file, lo, hi, o)?;
        focus_range_hint(od, root, file, lo, o);
        return Ok(true);
    }
    if is_regular_or_other(file) != Some(false) {
        // Container:member.
        let parent = match od.resolve_symbol(&b(file)) {
            Ok(p) => p,
            Err(Error::Ambiguous { ref candidates, .. }) => {
                let member = b(rest);
                let mut found: Vec<SymbolInfo> = Vec::new();
                for c in candidates {
                    if let Some(m) = member_symbol(od, c, &member) {
                        if !found.iter().any(|x| {
                            x.file == m.file
                                && x.start_line == m.start_line
                                && x.end_line == m.end_line
                                && x.name == m.name
                        }) {
                            found.push(m);
                        }
                    }
                }
                match found.len() {
                    1 => {
                        print_symbol(&found[0], root, pad, o)?;
                        return Ok(true);
                    }
                    n if n > 1 => {
                        let e = Error::Ambiguous { name: b(target).into_owned(), candidates: found };
                        if let Some(b) = ambiguity_ballot(&e, root) {
                            o.stderr.extend_from_slice(&b);
                        }
                        return Ok(false);
                    }
                    _ => {
                        let e = Error::Ambiguous { name: b(file).into_owned(), candidates: candidates.clone() };
                        if let Some(b) = ambiguity_ballot(&e, root) {
                            o.stderr.extend_from_slice(&b);
                        }
                        return Ok(false);
                    }
                }
            }
            Err(_) => {
                gw!(o.stderr, "rnav focus: {} is neither a file nor a symbol\n", quote(&b(file)));
                return Ok(false);
            }
        };
        return match member_symbol(od, &parent, &b(rest)) {
            Some(s) => {
                print_symbol(&s, root, pad, o)?;
                Ok(true)
            }
            None => {
                let pr = rel_path(&parent.file, root);
                o.stderr
                    .extend_from_slice(format!("rnav focus: no {} inside {} ", quote(&b(rest)), parent.typ).as_bytes());
                o.stderr.extend_from_slice(&display_name(&parent));
                gw!(
                    o.stderr,
                    " ({}:{}-{}) — `rnav focus {}` outlines it\n",
                    pr,
                    parent.start_line,
                    parent.end_line,
                    pr
                );
                Ok(false)
            }
        };
    }
    let gerr = match od.get_symbol(file, &b(rest)) {
        Ok(s) => {
            print_symbol(&s, root, pad, o)?;
            return Ok(true);
        }
        Err(e) => e,
    };
    if let Some((a, b_)) = rest.split_once('-') {
        if let (Ok(s1), Ok(s2)) = (od.get_symbol(file, &b(a)), od.get_symbol(file, &b(b_))) {
            let (s1, s2) = if s1.start_line > s2.start_line { (s2, s1) } else { (s1, s2) };
            let (lo, hi) = pad_span(s1.start_line as i64, s2.end_line as i64, pad);
            gw!(o.stdout, "{}:{}-{}  {} ", rel_path(&s1.file, root), lo, hi, s1.typ);
            o.stdout.extend_from_slice(&display_name(&s1));
            let _ = write!(o.stdout, " … {} ", s2.typ);
            o.stdout.extend_from_slice(&display_name(&s2));
            o.stdout.push(b'\n');
            focus_lines(&s1.file, lo, hi, o)?;
            return Ok(true);
        }
    }
    if symstore::file_scoped(file) {
        let m = path_symbols(od, file, rest);
        match m.len() {
            0 => {}
            1 => {
                print_symbol(&m[0], root, pad, o)?;
                return Ok(true);
            }
            n => {
                gw!(o.stderr, "rnav focus: {} matches {} addresses in {} — pick one:\n", quote(&b(rest)), n, file);
                for c in &m {
                    o.stderr.extend_from_slice(b"  rnav focus ");
                    o.stderr.extend_from_slice(&shell_addr(&rel_path(&c.file, root), &c.name));
                    let _ = writeln!(o.stderr, "    # {}, line {}", c.typ, c.start_line);
                }
                return Ok(false);
            }
        }
    }
    o.stderr.extend_from_slice(b"rnav focus: ");
    o.stderr.extend_from_slice(&gerr.text(&od.root));
    o.stderr.push(b'\n');
    Ok(false)
}

/// The smallest symbol of file around line.
fn enclosing_symbol(od: &Store, file: &str, line: i64) -> Option<SymbolInfo> {
    let syms = od.symbols_by_file(file).ok()?;
    let mut best: Option<&SymbolInfo> = None;
    for s in syms.iter() {
        if s.start_line as i64 <= line && line <= s.end_line as i64 {
            let sp = s.end_line.wrapping_sub(s.start_line);
            if best.is_none_or(|b| sp < b.end_line.wrapping_sub(b.start_line)) {
                best = Some(s);
            }
        }
    }
    best.cloned()
}

/// The member `member` of `parent`: the smallest one in its file with
/// `parent` as receiver or inside its span, else a search by name.
fn member_symbol(od: &Store, parent: &SymbolInfo, member: &[u8]) -> Option<SymbolInfo> {
    let mut best: Option<SymbolInfo> = None;
    let better = |s: &SymbolInfo, best: &mut Option<SymbolInfo>| {
        let sp = s.end_line.wrapping_sub(s.start_line);
        if best.as_ref().is_none_or(|b| sp < b.end_line.wrapping_sub(b.start_line)) {
            *best = Some(s.clone());
        }
    };
    if let Ok(syms) = od.symbols_by_file(&parent.file) {
        for s in syms.iter() {
            if s.name != member {
                continue;
            }
            if s.receiver == parent.name || (s.start_line >= parent.start_line && s.end_line <= parent.end_line) {
                better(s, &mut best);
            }
        }
    }
    if best.is_some() {
        return best;
    }
    for s in od.search_symbols(member, 50) {
        if s.name == member && s.receiver == parent.name {
            better(&s, &mut best);
        }
    }
    best
}

/// A partial address inside a file-scoped outline.
fn path_symbols(od: &Store, file: &str, want: &str) -> Vec<SymbolInfo> {
    let Ok(syms) = od.symbols_by_file(file) else { return Vec::new() };
    if want.is_empty() {
        return Vec::new();
    }
    let want = unquote_labels(want);
    let w = &*b(&want);
    let (mut exact, mut suffix) = (Vec::new(), Vec::new());
    let bracketed = [b"[", w, b"]"].concat();
    for s in syms.iter() {
        let name = &s.name;
        if name.as_slice() == w {
            exact.push(s.clone());
        } else if name.ends_with(&bracketed) {
            suffix.push(s.clone());
        } else if name.ends_with(w) && name.len() > w.len() {
            let b = name[name.len() - w.len() - 1];
            if b == b'.' || b == b':' || w[0] == b'[' {
                suffix.push(s.clone());
            }
        }
    }
    if !exact.is_empty() {
        exact
    } else {
        suffix
    }
}

/// ["label"] and ['label'] become [label].
fn unquote_labels(mut s: &str) -> String {
    let mut b = String::new();
    loop {
        let Some(i) = s.find('[') else {
            b.push_str(s);
            return b;
        };
        let by = s.as_bytes();
        if i + 2 >= s.len() || (by[i + 1] != b'"' && by[i + 1] != b'\'') {
            b.push_str(s);
            return b;
        }
        let q = by[i + 1] as char;
        let close = format!("{q}]");
        let Some(j) = s[i + 2..].find(&close) else {
            b.push_str(s);
            return b;
        };
        b.push_str(&s[..i + 1]);
        b.push_str(&s[i + 2..i + 2 + j]);
        b.push(']');
        s = &s[i + 2 + j + 2..];
    }
}

/// Prints a symbol's header and source (padded by `pad` lines).
fn print_symbol(s: &SymbolInfo, root: &str, pad: i64, o: &mut Out) -> R<()> {
    let r = rel_path(&s.file, root);
    if pad > 0 {
        let (lo, hi) = pad_span(s.start_line as i64, s.end_line as i64, pad);
        gw!(o.stdout, "{r}:{lo}-{hi}  {} ", s.typ);
        o.stdout.extend_from_slice(&display_name(s));
        let _ = writeln!(o.stdout, " (±{pad} lines)");
        return focus_lines(&s.file, lo, hi, o);
    }
    gw!(o.stdout, "{r}:{}-{}  {} ", s.start_line, s.end_line, s.typ);
    o.stdout.extend_from_slice(&display_name(s));
    o.stdout.push(b'\n');
    let body = read_line_range(&s.file, s.start_line as i64, s.end_line as i64);
    // display only: CRLF files
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        if body[i] == b'\r' && body.get(i + 1) == Some(&b'\n') {
            out.push(b'\n');
            i += 2;
        } else {
            out.push(body[i]);
            i += 1;
        }
    }
    if out.last() == Some(&b'\r') {
        out.pop();
    }
    o.stdout.extend_from_slice(&out);
    o.stdout.push(b'\n');
    Ok(())
}

/// Lines lo..hi joined, "" on any failure.
fn read_line_range(file: &str, lo: i64, hi: i64) -> Vec<u8> {
    let Ok(data) = crate::fsx::read(crate::bstr::os(file)) else { return Vec::new() };
    let lines: Vec<&[u8]> = data.split(|&c| c == b'\n').collect();
    let lo = lo.max(1);
    let hi = hi.min(lines.len() as i64);
    if lo > hi {
        return Vec::new();
    }
    lines[(lo - 1) as usize..hi as usize].join(&b'\n')
}

/// Numbered lines lo..hi (clamped), CR dropped; a read error exits 1 at
/// once.
fn focus_lines(file: &str, lo: i64, hi: i64, o: &mut Out) -> R<()> {
    let data = match symstore::read_file(file) {
        Ok(d) => d,
        Err(e) => return Err(die(o, format!("rnav focus: {e}\n"), 1)),
    };
    let lines: Vec<&[u8]> = data.split(|&c| c == b'\n').collect();
    let lo = lo.max(1);
    let hi = hi.min(lines.len() as i64);
    let mut i = lo;
    while i <= hi {
        let l = lines[(i - 1) as usize];
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        let _ = write!(o.stdout, "{i}\t");
        o.stdout.extend_from_slice(l);
        o.stdout.push(b'\n');
        i += 1;
    }
    Ok(())
}

/// The stderr hint naming the symbol a line range is inside.
fn focus_range_hint(od: &Store, root: &str, file: &str, lo: i64, o: &mut Out) {
    let Some(sym) = enclosing_symbol(od, file, lo) else { return };
    let _ = write!(o.stderr, "hint: these lines are inside {} ", sym.typ);
    o.stderr.extend_from_slice(&sym.name);
    o.stderr.extend_from_slice(" — address as ".as_bytes());
    o.stderr.extend_from_slice(&shell_addr(&rel_path(&sym.file, root), &sym.name));
    o.stderr.extend_from_slice(b" to survive edits (line numbers drift)\n");
}

/// Real lines (a trailing newline adds none); None if unreadable
/// or empty.
fn line_count(file: &str) -> Option<i64> {
    let data = crate::fsx::read(crate::bstr::os(file)).ok()?;
    if data.is_empty() {
        return None;
    }
    let mut n = data.iter().filter(|&&c| c == b'\n').count() as i64;
    if data.last() != Some(&b'\n') {
        n += 1;
    }
    Some(n)
}

/// A file's outline (or its source, if short or symbol-less).
fn focus_outline(od: &Store, file: &str, o: &mut Out) -> R<()> {
    let syms = match od.symbols_by_file(file) {
        Ok(s) => s,
        Err(e) => return Err(die(o, format!("rnav focus: {e}\n"), 1)),
    };
    if let Some(n) = line_count(file) {
        if syms.is_empty() || n <= OUTLINE_FLOOR {
            focus_lines(file, 1, n, o)?;
            let why =
                if syms.is_empty() { "no symbols indexed".to_string() } else { format!("{} symbols", syms.len()) };
            gw!(o.stderr, "\n{file} — {n} lines, {why}; showed source\n");
            if symstore::file_scoped(file) && !syms.is_empty() {
                o.stderr.extend_from_slice(b"addresses (rnav focus ");
                o.stderr.extend_from_slice(&shell_addr(file, b"<name>"));
                o.stderr.extend_from_slice(b"):\n");
                let mut tw = TabWriter::new();
                for s in syms.iter() {
                    let mut l = format!("  {}\t{}\t", s.start_line, s.typ).into_bytes();
                    l.extend_from_slice(&s.name);
                    l.push(b'\n');
                    tw.write(&l);
                }
                o.stderr.extend_from_slice(&tw.finish());
            }
            return Ok(());
        }
    }
    let scoped = symstore::file_scoped(file);
    // One read of the file serves every symbol's signature.
    let src = if scoped { None } else { syms.first().map(|s| crate::fsx::read(crate::bstr::os(&s.file))) };
    let mut tw = TabWriter::new();
    for s in syms.iter() {
        let mut l = format!("{}\t{}\t", s.start_line, s.typ).into_bytes();
        if scoped {
            l.extend_from_slice(&s.name);
        } else {
            let sig = match &src {
                Some(Ok(data)) if (s.end_byte as usize) <= data.len() => {
                    signature::from_source(&s.file, s.typ, &s.name, s.start_byte, s.end_byte, data)
                }
                _ => [s.typ.as_bytes(), b" ", &s.name[..]].concat(),
            };
            l.extend_from_slice(signature::one_line(&sig));
        }
        l.push(b'\n');
        tw.write(&l);
    }
    o.stdout.extend_from_slice(&tw.finish());
    gw!(o.stderr, "\n{file} — {} symbols\n", syms.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(cut_addr("a.go:F"), ("a.go", "F", true));
        assert_eq!(cut_addr("C:/x.go:F"), ("C:/x.go", "F", true));
        assert_eq!(cut_addr("x"), ("x", "", false));
        assert!(is_line_range("+1-+3"));
        assert!(!is_line_range("1-"));
        assert!(is_line_number("+5"));
        assert!(!is_line_number("0"));
        assert_eq!(unquote_labels("steps[\"Verify x\"].a['b']"), "steps[Verify x].a[b]");
        assert_eq!(shell_addr("a.yml", b"x y"), b"'a.yml:x y'");
        assert_eq!(shell_addr("a.go", b"F"), b"a.go:F");
    }
}

#[cfg(test)]
mod cases {
    use super::*;

    fn sym(name: &str, file: &str) -> SymbolInfo {
        SymbolInfo {
            typ: "function",
            name: name.into(),
            file: file.into(),
            start_line: 0,
            end_line: 0,
            start_byte: 0,
            end_byte: 0,
            receiver: vec![],
        }
    }

    #[test]
    fn is_testish_cases() {
        for (n, f) in [
            ("TestFoo", "a.go"),
            ("BenchmarkX", "a.go"),
            ("ExampleY", "a.go"),
            ("helper", "pkg/foo_test.go"),
            ("helper", "pkg/foo.test.ts"),
            ("test_thing", "x.py"),
            ("helper", "src/tests/util.go"),
            ("helper", "src/test/util.go"),
        ] {
            assert!(is_testish(&sym(n, f)), "{n} {f}");
        }
        for (n, f) in [("BuildIndex", "internal/codeindex/codeindex.go"), ("Latest", "contestant.go")] {
            assert!(!is_testish(&sym(n, f)), "{n} {f}");
        }
    }

    #[test]
    fn pad_span_and_ranges() {
        assert_eq!(pad_span(10, 20, 0), (10, 20));
        assert_eq!(pad_span(10, 20, 5), (5, 25));
        assert_eq!(pad_span(3, 4, 10), (1, 14), "clamped at line 1");
        assert_eq!(parse_line_range("120-140"), (120, 140));
        for s in ["10-25", "1-1", "0-999"] {
            assert!(is_line_range(s), "{s}");
        }
        for s in ["10", "a-b", "10-", "-25", "10-25-30", "Symbol"] {
            assert!(!is_line_range(s), "{s}");
        }
    }

    #[test]
    fn ambiguity_ballot_lists_candidates() {
        let mut c1 = sym("Balancer", "/repo/balancer.c");
        c1.typ = "struct";
        c1.start_line = 3;
        let mut c2 = sym("Balancer", "/repo/balancer.h");
        c2.typ = "type";
        c2.start_line = 4;
        let err = Error::Ambiguous { name: b"Balancer".to_vec(), candidates: vec![c1, c2] };
        let got = String::from_utf8(ambiguity_ballot(&err, "/repo").unwrap()).unwrap();
        for want in [
            "\"Balancer\" has 2 definitions",
            "rnav focus balancer.c:Balancer",
            "# struct, line 3",
            "rnav focus balancer.h:Balancer",
            "# type, line 4",
        ] {
            assert!(got.contains(want), "ballot missing {want:?}:\n{got}");
        }
        assert!(ambiguity_ballot(&Error::Msg(b"plain miss".to_vec()), "/repo").is_none());
    }
}
