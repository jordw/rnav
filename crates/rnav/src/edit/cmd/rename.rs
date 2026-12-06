//! `plan rename` / `commit rename` (internal/dispatch: runPlan's and
//! runCommit's rename path, parseRenameIntent, renameFlags, renderExpanded,
//! definitionSites, renameSummary): the ballot, the vote, `--code`'s
//! one-shot with its refusals, the stale-plan guard, and the report of what
//! of the old name is left. vote.rs holds the planner and the ballot.

use super::vote::{self, VPlan};
use super::*;
use crate::bstr::dec;
use crate::refscmd;
use std::collections::{HashMap, HashSet};

/// flagSpecs["plan rename"] / ["commit rename"] (`--include-text` hidden).
pub(super) const PLAN_FLAGS: (&[&str], &[&str]) =
    (&["--in", "--round", "--expand", "--to"], &["--substring", "--include-text"]);
pub(super) const COMMIT_FLAGS: (&[&str], &[&str]) =
    (&["--in", "--round", "--to"], &["--force", "--substring", "--code", "--verify", "--include-text"]);

/// parseRenameIntent: `rename Old --to New` or `rename 'Old->New'`.
fn parse_rename_intent(cmd: &str, args: &[Arg], to_new: &[u8]) -> (String, String) {
    let usage = || -> ! {
        let tail = if cmd == "commit" { " <mask> [--verify]" } else { "" };
        eout!("rnav {cmd}: usage: {cmd} rename Old --to New{tail}  (or quoted 'Old->New')\n");
        exit(2)
    };
    if args.len() < 2 || args[0] != b"rename" {
        usage();
    }
    if !to_new.is_empty() {
        return (s(&args[1]), s(to_new));
    }
    // plan.ParseRename.
    let arg = &args[1];
    let cut = arg.windows(2).position(|w| w == b"->");
    let (a, b) = match cut {
        Some(i) => (trim_space(&arg[..i]), trim_space(&arg[i + 2..])),
        None => (trim_space(arg), &b""[..]),
    };
    if cut.is_none() || a.is_empty() || b.is_empty() {
        eout!("rnav {cmd}: rename intent must be Old->New, got {}\n", quote(arg));
        usage();
    }
    (s(a), s(b))
}

/// renameFlags.
fn rename_flags(scope: &str, round: &str, substring: bool) -> String {
    let mut f = String::new();
    if !scope.is_empty() {
        f += &format!(" --in {scope}");
    }
    if !round.is_empty() {
        f += &format!(" --round {round}");
    }
    if substring {
        f += " --substring";
    }
    f
}

pub(super) fn run_plan(args: &[Arg]) {
    check_cmd_flags("plan rename", args);
    let root = must_wd("plan");
    let (args, scope) = take_scope(&root, args);
    let (args, round) = take_flag_value(&args, "--round");
    let (args, expand) = take_flag_value(&args, "--expand");
    let (args, to_new) = take_flag_value(&args, "--to");
    let (args, _) = take_flag(&args, "--include-text");
    let (args, substring) = take_flag(&args, "--substring");
    let (old, new) = parse_rename_intent("plan", &args, &to_new);
    let round = s(&round);
    let pl = vote::rename(&root, &dec(&old), &dec(&new), &scope, &round, substring).unwrap_or_else(|e| {
        eout!("rnav plan: {e}\n");
        exit(1)
    });
    if !expand.is_empty() {
        render_expanded(&pl, &s(&expand), &root);
        return;
    }
    vote::render_ballot(&pl, &root);
    warn_generated(&root, "plan touches", &pl.files());
    let flags = rename_flags(&scope, &round, substring);
    let wider = if pl.total > pl.hunks.len() {
        format!(" ({} more in wider rounds — re-run with --round wide|widest)", pl.total - pl.hunks.len())
    } else {
        String::new()
    };
    vote::record_plan(&root, &vote::key("rename", &dec(&old), &dec(&new), &scope, &round, substring), &pl);
    eout!(
        "\nplan — {} candidate hunks (rename {old} -> {new}{flags}){wider}. Vote a bit-vector, then:\n  rnav commit rename {old} --to {new}{flags} <mask> --verify\n",
        pl.hunks.len()
    );
}

/// parseIDs: a comma list of ids, or "all".
fn parse_ids(spec: &str, n: usize) -> HashSet<i64> {
    if spec == "all" {
        return (0..n as i64).collect();
    }
    spec.split(',').filter_map(|p| atoi(&s(trim_space(p.as_bytes())))).collect()
}

/// readLineRange: lines lo..hi joined ("" when unreadable or empty).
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

/// renderExpanded: the named hunks with their enclosing symbol's body.
fn render_expanded(pl: &VPlan, spec: &str, root: &str) {
    let want = parse_ids(spec, pl.hunks.len());
    let _ = vote::rnav_dir(root); // NewOnDemand(root)
    let mut parsed: HashMap<String, Option<Vec<refscmd::Sym>>> = HashMap::new();
    for h in &pl.hunks {
        if !want.contains(&(h.id as i64)) {
            continue;
        }
        let (mut lo, mut hi) = (h.line as i64 - 6, h.line as i64 + 6);
        let mut label = "±6 lines".to_string();
        let rel = rel_path(&h.file, root);
        let abs = if OS.is_abs(&rel) { rel.clone() } else { OS.join(&[root, &rel]) };
        let syms = parsed.entry(abs.clone()).or_insert_with(|| refscmd::parse_file(&abs));
        if let Some(sym) = syms.as_deref().and_then(|ss| refscmd::enclosing(ss, h.line)) {
            lo = sym.start_line as i64;
            hi = sym.end_line as i64;
            label = format!("{} {}", sym.typ, crate::bstr::enc(&sym.name));
        }
        out(&dec(&format!("[{}] {rel}:{}  (in {label})\n", h.id, h.line)));
        for line in read_line_range(&h.file, lo, hi).split(|&c| c == b'\n') {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            out(&[b"    ", line, b"\n"].concat());
        }
        out(b"\n");
    }
}

/// definitionSites: the code hunks on a definition of name (refs's roles),
/// one per file stem. A symbol starting at line 0 (Go indexes line -1 and
/// panics) ends the command as Go's panic does (refscmd::LINE_ZERO_PANIC).
fn definition_sites(root: &str, name: &[u8], pl: &VPlan) -> Vec<String> {
    let _ = vote::rnav_dir(root); // NewOnDemand(root)
    let mut files = refscmd::Files::default();
    let mut seen: HashMap<String, std::sync::Arc<HashMap<usize, &str>>> = HashMap::new();
    let mut defs = Vec::new();
    let mut stems = HashSet::new();
    for h in &pl.hunks {
        if h.class != "code" {
            continue;
        }
        // roler.defLines, once per file (it reads the file: os.ReadFile,
        // nil on an error).
        let roles = match seen.get(&h.file) {
            Some(r) => r.clone(),
            None => {
                let data = crate::fsx::read(crate::bstr::os(&h.file)).unwrap_or_default();
                let r = files.def_lines(&h.file, &data, name).unwrap_or_else(|_| {
                    err(refscmd::LINE_ZERO_PANIC.as_bytes());
                    exit(2)
                });
                seen.insert(h.file.clone(), r.clone());
                r
            }
        };
        if roles.get(&h.line) != Some(&"def") {
            continue;
        }
        let rel = rel_path(&h.file, root);
        let stem = rel[..rel.len() - ext(&rel).len()].to_string();
        if !stems.insert(stem) {
            continue;
        }
        defs.push(format!("{rel}:{}", h.line));
    }
    defs
}

/// filepath.Ext.
fn ext(p: &str) -> &str {
    let b = p.as_bytes();
    let mut i = b.len();
    while i > 0 && !OS.is_sep(b[i - 1]) {
        i -= 1;
        if b[i] == b'.' {
            return &p[i..];
        }
    }
    ""
}

pub(super) fn run_commit(args: &[Arg]) {
    check_cmd_flags("commit rename", args);
    let args = take_verify(args);
    let (args, code_only) = take_flag(&args, "--code");
    let force = args.iter().any(|a| a == b"--force");
    let rest: Vec<Arg> = args.into_iter().filter(|a| a != b"--force").collect();
    let root = must_wd("commit");
    let (rest, scope) = take_scope(&root, &rest);
    let (rest, round) = take_flag_value(&rest, "--round");
    let (rest, to_new) = take_flag_value(&rest, "--to");
    let (rest, _) = take_flag(&rest, "--include-text");
    let (rest, substring) = take_flag(&rest, "--substring");
    let (old, new) = parse_rename_intent("commit", &rest, &to_new);
    let round = s(&round);
    let mut mask: Vec<u8> = rest.get(2).cloned().unwrap_or_default();
    if rest.len() > 3 {
        eout!("rnav commit: unexpected argument {} after the mask\n", quote(&rest[3]));
        exit(2);
    }
    let pl = vote::rename(&root, &dec(&old), &dec(&new), &scope, &round, substring).unwrap_or_else(|e| {
        eout!("rnav commit: {e}\n");
        exit(1)
    });
    let flags = rename_flags(&scope, &round, substring);
    let key = vote::key("rename", &dec(&old), &dec(&new), &scope, &round, substring);
    if code_only {
        if !mask.is_empty() {
            err(b"rnav commit: --code votes for you; drop the mask (or drop --code and vote)\n");
            exit(2);
        }
        let n_code = pl.hunks.iter().filter(|h| h.class == "code").count();
        if n_code == 0 {
            eout!("rnav commit: no code occurrences of {old} to rename (`rnav plan rename {old} --to {new}{flags}` lists any in comments and strings)\n");
            let doubt = vote::doubtful_tail(&pl);
            if !doubt.is_empty() {
                eout!(
                    "  but {} may be mislabelled code ({}): plan and vote it\n",
                    vote::doubt_summary(&doubt),
                    vote::doubt_reason(&doubt)
                );
            }
            exit(1);
        }
        let defs = definition_sites(&root, &dec(&old), &pl);
        if defs.len() > 1 && !force && !substring {
            vote::render_ballot(&pl, &root);
            vote::record_plan(&root, &key, &pl);
            eout!(
                "\nrnav commit: nothing applied — {old} has {} definitions ({}), so --code can't tell which one you mean.\n  One symbol (prototype + body, interface + implementations)?  rnav commit rename {old} --to {new}{flags} --code --force --verify\n  Different symbols? vote the ballot above:                   rnav commit rename {old} --to {new}{flags} <mask> --verify\n",
                defs.len(),
                defs.join(", ")
            );
            exit(1);
        }
        let doubt = vote::doubtful_tail(&pl);
        if !doubt.is_empty() {
            vote::render_ballot(&pl, &root);
            vote::record_plan(&root, &key, &pl);
            eout!(
                "\nrnav commit: nothing applied — {} may be mislabelled code ({}), so --code won't guess.\n  Vote the ballot above (1 renames, 0 skips):  rnav commit rename {old} --to {new}{flags} <mask> --verify\n",
                vote::doubt_summary(&doubt),
                vote::doubt_reason(&doubt)
            );
            exit(1);
        }
        mask = vec![b'1'; n_code];
    }
    vote::check_mask("commit", &mask, &pl);
    let dir = vote::rnav_dir(&root);
    if !mask.is_empty() && !force && !code_only {
        vote::require_fresh(&dir, &key, &pl, "rename", &format!("rnav plan rename {old} --to {new}{flags}"));
    }
    let before = pl.snapshot();
    let n = vote::apply_or_exit(&pl, &mask);
    vote::consume(&dir, &key);
    eout!("committed {n}/{} hunks: rename {old}->{new}\n", pl.hunks.len());
    rename_summary(&root, &old, &new, &scope, &mask, &pl, substring);
    // afterCommit(report=false): a rename's sites are the ballot itself.
    let changed = changed_files(&before);
    warn_generated(&root, "edited", &changed);
    run_verify(&root, &changed);
}

/// renameSummary: where the rename landed and what of the old name is left.
fn rename_summary(root: &str, old: &str, new: &str, scope: &str, mask: &[u8], pl: &VPlan, substring: bool) {
    let mut per_file: HashMap<&str, usize> = HashMap::new();
    let mut renamed: HashSet<(&str, usize)> = HashSet::new();
    for (i, h) in pl.hunks.iter().enumerate() {
        if !mask.is_empty() && mask.get(i) != Some(&b'1') {
            continue;
        }
        renamed.insert((h.file.as_str(), h.line));
        *per_file.entry(h.file.as_str()).or_default() += 1;
    }
    // Go's sorted file list: byte order of the paths.
    let mut per_file: Vec<(&str, usize)> = per_file.into_iter().collect();
    per_file.sort_by(|a, b| crate::bstr::cmp(a.0, b.0));
    let mut parts = Vec::new();
    let mut n = 0;
    for (i, (f, c)) in per_file.iter().enumerate() {
        n += c;
        if i < 8 {
            parts.push(format!("{} {c}", rel_path(f, root)));
        }
    }
    if per_file.len() > 8 {
        parts.push(format!("+{} more files", per_file.len() - 8));
    }
    eout!("  renamed {n} site(s) in {} file(s): {}\n", per_file.len(), parts.join(", "));
    if substring {
        return;
    }
    let rnav_dir = crate::files::home_rnav_dir(&crate::bstr::os(root));
    let mut sc = plan::ScopeCache::new(root);
    let occ = refscmd::find(root, &rnav_dir, &dec(old), &|_: &str| true);
    let (mut code, mut doubt) = (Vec::new(), Vec::new());
    let mut other = 0;
    for o in &occ {
        if !sc.in_scope(&o.abs, scope) {
            continue;
        }
        if o.occ.class == refs::Class::Code {
            code.push(o);
        } else {
            other += 1;
            if o.occ.suspect || renamed.contains(&(o.abs.as_str(), o.occ.line)) {
                doubt.push(o);
            }
        }
    }
    let tail = if other > 0 { format!("; {other} in comments/strings, unchanged") } else { String::new() };
    if code.is_empty() {
        if !doubt.is_empty() {
            eout!("  left: no occurrences of {old} the classifier calls code{tail}\n");
        } else {
            eout!("  left: no code occurrences of {old}{tail}\n");
        }
    } else {
        eout!("  left: {} code occurrence(s) of {old} not renamed{tail}:\n", code.len());
        for (i, o) in code.iter().enumerate() {
            if i == 5 {
                eout!("    … {} more (rnav refs {old})\n", code.len() - 5);
                break;
            }
            err(&[&*dec(&format!("    {}:{}  ", rel_path(&o.abs, root), o.occ.line)), &o.occ.text, b"\n"].concat());
        }
    }
    if doubt.is_empty() {
        return;
    }
    eout!("  check: {} of the comment/string occurrence(s) of {old} share a renamed line or sit in a string that never closes — the classifier may have misread code:\n", doubt.len());
    for (i, o) in doubt.iter().enumerate() {
        if i == 5 {
            eout!("    … {} more (rnav plan rename {old} --to {new})\n", doubt.len() - 5);
            break;
        }
        err(&[
            &*dec(&format!("    {}:{}  {}  ", rel_path(&o.abs, root), o.occ.line, o.occ.class.as_str())),
            &o.occ.text,
            b"\n",
        ]
        .concat());
    }
}
