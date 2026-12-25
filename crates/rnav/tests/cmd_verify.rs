//! `commit … --verify` choosing its check, end to end: the project hook,
//! then $RNAV_VERIFY_CMD, else none (exit 3).
mod common;
use common::*;

fn commit_verify(r: &Repo, env: &[(&str, &str)]) -> Run {
    r.run(&r.root, &["commit", "create", "new.txt", "--content", "x", "--verify"], None, env)
}

#[test]
fn verify_command_priority() {
    // Nothing configured (even with project manifest files): not run (exit 3),
    // suggesting `rnav verify --save`.
    let r = Repo::plain("vnone", &[]);
    let run = commit_verify(&r, &[]);
    assert_eq!(run.code, 3, "{run:?}");
    assert!(run.out().contains("verify: NOT RUN"), "{run:?}");

    let r = Repo::plain("vgo", &[("go.mod", "module x\n")]);
    let run = commit_verify(&r, &[]);
    assert_eq!(run.code, 3, "{run:?}");
    assert!(run.out().contains("verify: NOT RUN"), "{run:?}");
    assert!(run.out().contains("go vet ./..."), "{run:?}");

    // $RNAV_VERIFY_CMD runs through sh.
    let r = Repo::plain("venv", &[("go.mod", "module x\n")]);
    let run = commit_verify(&r, &[("RNAV_VERIFY_CMD", "echo checked-by-env")]);
    run.ok();
    assert!(run.out().contains("verify: OK ($RNAV_VERIFY_CMD)"), "{run:?}");

    // The project hook wins over $RNAV_VERIFY_CMD.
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
