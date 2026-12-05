# rnav help verify — the build check after an edit

`--verify` on any commit runs the project's check after the splice:

1. an executable `.rnav/verify` script, if present;
2. else `$RNAV_VERIFY_CMD` (run via `sh -c`);
3. else `go vet ./...` in a Go module.

**On Windows**, `.rnav/verify` is a shell script, run with Git for Windows'
`sh.exe` (found on PATH or next to `git`); without Git for Windows it is
refused. `$RNAV_VERIFY_CMD` is the Windows-native route: it runs through `sh`
when there is one, else through `cmd.exe /c` as typed
(`set RNAV_VERIFY_CMD=go build ./... && go test ./...`).

With none of those the edit is still applied and the command **exits 3**,
printing the check it detected (Rails, rspec, npm/pnpm/yarn, cargo, swift,
pytest, `make test`, docker compose). Confirm it once with `rnav verify --save`
(or `rnav verify --save '<cmd>'`); `rnav verify --detect` shows what would run.

- `--verify=related` also sets `$RNAV_RELATED_TESTS` to the tests mapped from
  the changed files (`app/x/foo.rb` → `test/x/foo_test.rb`, `foo.ts` →
  `foo.test.ts`, …; Go: the changed packages). A saved `.rnav/verify` passes it
  to the runner so only those run. `$RNAV_CHANGED_FILES` is always set.
- A **failed** verify ends with the failures as addresses: every first-party
  `file:line` in the log (compilers, go test, minitest, rspec, pytest, tsc)
  resolved to its enclosing symbol, with the source line and a
  `next: rnav focus …`. Long logs keep their tail; the full log is saved.
- A failed verify does not undo the edit. Fix forward, or `git checkout --`.
- Verify **watches the working tree**: if the check itself writes tracked files
  (a test run re-dumping a schema, a formatter), it prints
  `WARNING — the check itself changed N tracked file(s)` with a
  `git checkout --` to discard them.
- plan/commit warn when an edit touches a **generated file** (lock files, schema
  dumps, `*.pb.go`, `DO NOT EDIT` headers): regenerate those with their tool.

`--verify` checks that the result is consistent (it builds, tests pass), not
that you changed the right thing — a consistent over-rename compiles too.
