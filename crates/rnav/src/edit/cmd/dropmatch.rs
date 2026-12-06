//! `plan drop --match` / `commit drop --match <mask>` (internal/dispatch:
//! runPlanDrop's and runCommitDrop's match path): a voted deletion sweep,
//! one candidate per occurrence's enclosing statement (vote.rs's
//! drop_match), with rename's ballot, mask rules and stale-plan guard.
//! The range form (`--in file:lo-hi`) stays in cmd.rs.

use super::vote;
use super::*;

/// runPlanDrop, `--match` given (non-empty).
pub(super) fn run_plan(root: &str, m: &[u8], scope: &str) {
    let m = load_arg("plan", "--match", m);
    let pl = match vote::drop_match(root, &m, scope) {
        Ok(p) => p,
        Err(e) => {
            eout!("rnav plan: {e}\n");
            exit(1);
        }
    };
    let note = s(&in_note(&crate::bstr::dec(scope)));
    if pl.hunks.is_empty() {
        eout!("rnav plan drop: no occurrences of {}{note} — nothing to drop\n", quote(&m));
        exit(1);
    }
    vote::render_ballot(&pl, root);
    warn_generated(root, "plan touches", &pl.files());
    vote::record_plan(root, &vote::key("drop", &m, b"", scope, "", false), &pl);
    let q = quote(&m);
    eout!(
        "\nplan — {} candidate hunks (drop --match {q}{note}). Accepting a hunk deletes its whole line(s). Vote a bit-vector, then:\n  rnav commit drop --match {q}{note} <mask> --verify\n",
        pl.hunks.len()
    );
}

/// runCommitDrop, `--match` given: `args` are what is left after the
/// flags (args[1] is the mask).
pub(super) fn run_commit(root: &str, m: &[u8], scope: &str, args: &[Arg], force: bool) {
    let m = load_arg("commit", "--match", m);
    let pl = match vote::drop_match(root, &m, scope) {
        Ok(p) => p,
        Err(e) => {
            eout!("rnav commit: {e}\n");
            exit(1);
        }
    };
    let mask: Vec<u8> = args.get(1).cloned().unwrap_or_default();
    vote::check_mask("commit", &mask, &pl);
    let dir = vote::rnav_dir(root);
    let key = vote::key("drop", &m, b"", scope, "", false);
    let note = s(&in_note(&crate::bstr::dec(scope)));
    let q = quote(&m);
    if !mask.is_empty() && !force {
        vote::require_fresh(&dir, &key, &pl, "drop", &format!("rnav plan drop --match {q}{note}"));
    }
    let before = pl.snapshot();
    let n = vote::apply_or_exit(&pl, &mask);
    vote::consume(&dir, &key);
    eout!("dropped {n}/{} hunks: drop --match {q}\n", pl.hunks.len());
    after_commit(root, &before);
}
