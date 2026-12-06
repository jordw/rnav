//! `commit … --verify` choosing its check, ported from internal/dispatch
//! dispatch_test.go TestVerifyCommand_Priority (verifyCommand with an
//! injected environment; here the real one, end to end).
mod common;
use common::*;

fn commit_verify(r: &Repo, env: &[(&str, &str)]) -> Run {
    r.run(&r.root, &["commit", "create", "new.txt", "--content", "x", "--verify"], None, env)
}

#[test]
fn verify_command_priority() {
    // A Go module, no hook, no $RNAV_VERIFY_CMD: go vet (it may fail here
    // when go is absent; the label is what is checked).
    let r = Repo::plain("vgo", &[("go.mod", "module x\n")]);
    let run = commit_verify(&r, &[]);
    assert!(run.out().contains("(go vet ./...)"), "go default: {run:?}");

    // $RNAV_VERIFY_CMD beats the Go default, run through sh.
    let r = Repo::plain("venv", &[("go.mod", "module x\n")]);
    let run = commit_verify(&r, &[("RNAV_VERIFY_CMD", "echo checked-by-env")]);
    run.ok();
    assert!(run.out().contains("verify: OK ($RNAV_VERIFY_CMD)"), "{run:?}");

    // A non-Go project with nothing configured: not run (exit 3), not a silent pass.
    let r = Repo::plain("vnone", &[]);
    let run = commit_verify(&r, &[]);
    assert_eq!(run.code, 3, "{run:?}");
    assert!(run.out().contains("verify: NOT RUN"), "{run:?}");

    // The project hook wins over everything, the env override included.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let r = Repo::plain("vhook", &[("go.mod", "module x\n"), (".rnav/verify", "#!/bin/sh\nexit 0\n")]);
        std::fs::set_permissions(r.path(".rnav/verify"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let run = commit_verify(&r, &[("RNAV_VERIFY_CMD", "exit 1")]);
        run.ok();
        assert!(run.out().contains("verify: OK (.rnav/verify)"), "{run:?}");
    }
}
