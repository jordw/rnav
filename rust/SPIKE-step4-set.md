# Step 4c-1: `plan set` / `commit set` (JSON and YAML values by path)

Log of step 4c-1 (rust/README.md, "Next steps", item 4): Go's
internal/structedit, plan.Set and dispatch's runSet in the `rnav` binary,
byte-identical to Go. `handoff::NATIVE` is untouched; `set` runs natively
under `plan`/`commit` (already in `handoff::implemented()`) with
`RNAV_RS_NATIVE=plan,commit`. The test hook `__setdump` is added to
`implemented()`. Dates are 2026-12-06 (VM clock, UTC). Host: Linux arm64 VM.

## What runs natively

| module | Go it ports |
|---|---|
| `src/structedit.rs` (new) | internal/structedit, all of it: path.go (parsePath, readKey, formatPath), tree.go (FormatFor, the span tree, itemLabel, parse), flow.go (the JSON/JSONC and YAML-flow parser, unquote, isJSONNumber), yaml.go (the indentation parser: documents and markers, block maps and sequences, `- key:` items, anchors/tags, block scalars, wrapped plain scalars, flow values in block context), value.go (parseLiteral, typedScalar, the JSON encoder, renderJSON/renderYAML, plainSafe, looksTyped, indentLines/indentBlock), set.go (Set, child, insertable, notFound, replace, remove, insert, flowNested, yamlEntry, dedent, yamlUnit, jsonUnit). Plus the encoding/json behaviours the package leans on, exactly: `json.Valid` (Go's scanner, 10000-deep nesting limit, any byte ≥ 0x20 in strings), `json.Unmarshal` into a string (unquoteBytes: surrogate pairs, lone surrogates → U+FFFD, invalid UTF-8 → U+FFFD per byte), the string encoder with SetEscapeHTML(false) (gocompat), `%q` of a byte (strconv.QuoteRune) |
| `src/edit/cmd/set.rs` (new; a child module of cmd.rs, so it uses cmd's helpers without widening them) | dispatch/set.go (runSet: checkCmdFlags with dashArgs, takeVerify's argument rules, --value/--string/--delete/--create, positional parsing and every usage error, setValue's @file/@- newline trim, describeSet, setExcerpt) and plan/set.go (plan.Set: readSource, HashBytes, the one-hunk plan, the unified-diff preview) |

The commit goes through `edit/txn.rs` (the same transaction: commit lock,
plan-time hash guard, backup, temp, chmod, rename, rollback, EOL rule) and
the shared tail (`snapshot`, `apply_or_exit`, `after_commit`: the "now:"
report, the change listing, the generated-file warning). Edits to shared
files are small and additive: cmd.rs (the dispatch match, `mod set`),
edit/mod.rs (`bytes_util` is `pub(crate)`), main.rs (`mod structedit`, the
`__setdump` hook), handoff.rs (`__setdump`).

### What is handed to Go

Nothing set-specific. As for the other edits: a commit carrying
`--verify`/`--verify=…` (cmd.rs's `verify_seam`, until 4b's wiring lands;
`set.rs` already strips and validates the spellings the way takeVerify does,
so when the seam opens set only needs the mode passed on to `after_commit`),
an argument that is not UTF-8, and `rnav plan|commit <file> set …` (the verb
is not the first positional, so Go runs rename: it goes to Go as rename).

## Verification

All on this Linux VM. macOS and Windows: clippy here; the `native` CI job runs
rs-ci-diff step 8 there.

**Core differential** (`rust/rsdiff/set_diff.py`): `tools/setdump` (Go,
new) and `rnav __setdump` run the same framed cases through `structedit.Set`
/ `structedit::set` (FormatFor included); every result (span, text, action,
old bytes, normalized path, or the error message) compared byte for byte.
Sources: real files from 8 shallow clones (kubernetes, vscode,
bitnami/charts, prometheus-community/helm-charts, ansible-examples,
ansible-for-devops, actions/starter-workflows, argo-cd: k8s manifests, helm
charts and values, GitHub workflows, package.json, tsconfig/JSONC, ansible
playbooks), each also mutated half the time (CRLF, BOM, a cut line, a byte
deleted/inserted/duplicated, tabs, a second document, a `%YAML` header, no
final newline); synthetic documents from a grammar of the modelled
constructs; Go's own test cases and fuzz corpus and every string literal of
structedit's tests (`set_seeds.go` reads them from the Go AST); targeted
inputs (`EDGE_CASES`). Paths are probed from Go itself: a `--delete` of a
missing key fails with a NotFound that lists the keys or items there, so four
or five probe rounds walk each document as Go's parser sees it; ops then hit
existing paths, insert missing keys (with and without `--create`), delete,
and miss on purpose (bad indexes, labels, path syntax errors, invalid UTF-8).

| run | documents | cases | Go: errors / replace / insert / delete | diffs |
|---|---:|---:|---|---:|
| seed 1 (first run) | 800 | 9,530 | 5,547 / 2,984 / 620 / 379 | **0** |
| seed 2, + seeds and edge cases | ~4,600 | 56,085 | 32,545 / 17,226 / 3,853 / 2,461 | **0** |
| seed 11, 6,000 real files + 8,000 synthetic | ~17,000 | 209,853 | 121,165 / 65,816 / 13,682 / 9,190 | **0** |
| seed 12 | ~17,000 | 209,721 | 121,281 / 65,647 / 13,574 / 9,219 | **0** |
| seed 13 | ~17,000 | 209,025 | 121,562 / 64,942 / 13,408 / 9,113 | **0** |

**Go statement coverage of structedit** (setdump built with `-cover`,
`set_cov_gaps.py` lists the uncovered blocks): 95.7% after the first run;
the targeted inputs brought it to **97.6%**, and each of the 17 blocks left is
unreachable: `yamlEntry` never returns an error (5 `if err != nil` blocks in
set.go), `dedent`'s rewrite loop needs a common indent > 0 but the value was
`TrimSpace`d so its first line has none (5 blocks), `renderYAML`'s
`lit.block` case (callers handle block values first), `unquote`'s `len < 2`
(always called on a quoted token), `formatPath`'s index with an empty key,
`lineOf`'s `pos > len` (fail positions are ≤ len), the non-parseError
re-panic, the `panic("unreachable")` after the loop, `firstDocEnd`'s content
branch (only called when the first document has no content), and
`Result.Apply` (used by plan.Set, which the CLI oracle covers, not the core
dump).

**Seeded bugs** (`rust/rsdiff/set_mutants.py`): 14 one-line mutations of
`structedit.rs` (plainSafe, yamlUnit's default, the flow delete span,
surrogate pairs, label case folding, looksTyped, capList's cap, block-scalar
blank lines, jsonUnit's tabs, the excerpt cut, anchor keeping, JSON insert
separators, flow plain scalars and `#`, json.Valid's trailing comma), each
built and run against a 12k-case oracle run: 13/14 caught on the first pass;
the miss (a flow plain scalar ending at any `#`) showed no input had `x#y`
inside a flow collection, so the generator got one (`[a#b, c]`, `{k: v#w}`)
and the rerun caught it: **14/14**.

**CLI oracle** (`rust/rsdiff/set_oracle.py`, on editcore/difftest/oracle.py's
machinery): trees of real corpus files plus whole JSON/YAML files from the
corpora and set fixtures (CRLF, BOM, multi-document, empty, comment-only,
tabs, no extension, upper-case extension, read-only, a symlink, invalid
UTF-8 and NUL bytes, parse errors); 1–4 step sequences of `plan`/`commit
set` with paths probed from Go; every argument form (positional, `--value`,
`@file`, `@-`, `@@`, `--string`, `--create`, `--delete`, both values, too
many arguments, unknown flags, `-5`, `--`, a trailing `--value`, `--verify`
on plan and commit, relative/`./`/absolute/missing/directory files, cwd in a
subdir); stdin as a file, a pipe, an idle pipe. Compared per step: stdout,
stderr, exit code, every file's bytes, mode and symlink target, RNAV_HOME
and the lock files.

| run | cases | steps | native | Go exit 0 / 1 / 2 / 3 (written commits) | diffs |
|---|---:|---:|---:|---|---:|
| corpora, seed 1 | 150 | 240 | 202 | 97 / 81 / 61 / 1 (70) | **0** |
| corpora, seed 7 | 1,500 | 2,541 | 2,230 | 1,063 / 834 / 633 / 11 (700) | **0** |

The rest of each run went to Go on purpose: `--verify` (56 in the second
run) and the verb-after-the-file form, which Go runs as rename.

**Mutation list** (`rust/rsdiff/set-synthetic.txt` on mkcorpus-edit.sh's
corpus, scripts/rsdiff-edit): 71/71 lines identical (Go exits 49×0, 15×1,
7×2): replace/insert/delete in JSON, JSONC with comments and trailing commas,
minified JSON with a BOM, CRLF YAML, anchors/aliases/tags, block scalars,
flow collections, an empty file, a multi-document file, a read-only and a
0755 file, a symlink, labels (`steps[Test it]`), `--create` chains, values
from stdin and `@@`, unchanged values, every usage error, `@sub` runs (Go
resolves the file against the repo root, not the cwd), each followed by
`focus` reads of what it wrote.

**Crash safety** (`scripts/rs-edit-crash`, four set commits added: a JSON
replace, a delete in a CRLF YAML file, a `--create` insert through a symlink,
a block value from `@-` into a 0755 file): 28 abort points (`RNAV_RS_CRASH_AT`)
each leave the file old or new with mode and symlink kept, Go and Rust agree
on the recovery run after each, and 160 random SIGKILLs (Go and Rust) keep
the same invariants; 0 failures (91 crash points and 440 kills over all
eleven commits).

**Concurrency**: `concurrency_set_e2e_test.go` (new): two processes each
`commit set` a different key of one JSON file 15 times, retrying a commit
the hash guard refuses. Passes with Go alone and with `RNAV_E2E_RUST` (Go and
Rust processes interleaved through the same locks): 13 and 15 refusals
retried, no lost value, no leftovers. The other `TestConcurrent_*` tests pass
mixed too.

**Edges by hand**: a 300,000-deep JSON array and object, a 3,000-level YAML
map (`plan set` through each): same output and exit as Go (the command runs
on the 1 GiB big-stack thread, Go's own goroutine limit).

**Unit tests** (`cargo test`): JSON/YAML basics, unquote and json.Valid rules,
`%q` of a byte, setExcerpt/strings.Fields over bytes.

**Gates**: go test ./..., go vet, gofmt, cargo fmt --check, `cargo clippy
--workspace --all-targets -D warnings`, `cargo clippy -p rnav --all-targets
-D warnings` for x86_64-pc-windows-msvc and aarch64-apple-darwin: clean.
Full `scripts/rs-ci-diff` (with the new step 8): all differential checks
passed. Step 8 on this repo's JSON/YAML: 42,093 core cases, 0 diffs; CLI
oracle 0 diffs; set list 71/71; step 6's crash script with the set commits:
91 crash points, 220 kills, 0 failures.

## Diff classes found

None: every oracle run above had zero diffs. The one finding was in the
harness (the mutant the inputs could not see, above).

## Go behaviours matched (not fixed; worth knowing)

- The file argument is resolved against the repo root, not the working
  directory (`resolveFile`): `rnav commit set package.json …` from `sub/`
  edits the root's `package.json`, and `../package.json` from `sub/` points
  outside the repo.
- `rnav commit <file> set …` is a rename (the verb must be the first
  positional).
- `--value` as the last argument is not taken as a flag (no value follows),
  so it is reported as `unknown flag --value` with the usage.
- A plain string value is written plain without the YAML 1.1 typing check
  unless `--string` is given: `yes`, `on`, `0o17` land unquoted and read back
  as non-strings; with `--string` they are quoted.
- Text that is already valid JSON is written as typed into a JSON document,
  spacing included (`[ 1 , 2 ]`).
- setExcerpt and NotFound's excerpt cut at a byte count (57 and 37), so a
  multi-byte character can be split in the message.
- Labels match `name:` then `id:` case-insensitively (EqualFold), and only
  for maps; a numeric bracket on a map is a key (`[04]` finds `"04"`).
- Only the first YAML document is edited; an insert into an empty first
  document goes before the `---`/`...` that ends it.
- A set leaving the value as it was prints `unchanged: …` and exits 0
  without writing or printing a plan.
- Inserted lines in a CRLF file come out CRLF (the transaction's EOL rule).

## Left

- macOS and Windows: cross-compiled clippy only here; the `native` CI job runs
  step 8 (set_diff, set_oracle, the set list) and step 6 (the crash script with
  set commits) there.
- `--verify` on `commit set` is handed to Go with every other `--verify`
  commit until 4b's seam opens (fresh-seal); set.rs then needs only to pass
  the mode into `after_commit`.
- Non-UTF-8 arguments are handed to Go (as everywhere in the port).
