# Step 2a: native `orient` and `focus`

`rnav orient` and `rnav focus` run in Rust (`RNAV_RS_NATIVE=orient,focus`),
on the shared index and the parsers crate, byte-identical to Go: stdout,
stderr and exit code. They are **not** on `handoff::NATIVE`; that flip is
the parent's, after steps 2a–2c land and CI is green.

## What was built

| file | what | Go it ports |
|---|---|---|
| `crates/rnav/src/readcmd.rs` | both commands: flags, cwd/root/rebasing, ranking, `--address`, `--ballot`, every focus target form, batching, messages | `internal/dispatch/dispatch.go` (runOrient, resolveAddress, runFocus, focusTarget, focusOutline, printSymbol, memberSymbol, pathSymbols, …), `plan.InScope`, `search.MatchGlob`, `filepath.Rel` |
| `crates/rnav/src/symstore.rs` | the symbol layer: the index's symbol table (mmap, ghosts filtered), the dirty tracker, live parses (Parse + resolveReceivers), SearchSymbols, AllSymbols, ResolveSymbol, GetSymbol, did-you-mean, parseCandidateFiles | `internal/codeindex/ondemand/ondemand.go`, `store/symbols.go` (LoadSymbolIndex, QuerySymbolsWithIDs), `langs.go`, `langspec`, `strings.EqualFold` |
| `crates/rnav/src/signature.rs` | the outline's one-line signatures | `ondemand/signatures.go`, `blockscan.go` (firstTopLevelBrace), `lexkit.CFamilyStrings` |

Small additive edits to shared files: `main.rs` (two match arms, and
`rnav <cmd> --help`/`-h` is handed to Go for every command, as Go's main
answers it before dispatch), `handoff::implemented()` (+ orient, focus),
`extract.rs` (`parse_symbols`: parseFile's parse with the panic hook armed),
`index.rs` (`index_loads`: Go's `IndexedPaths != nil`), `Cargo.toml`
(memchr, already in the lock via parsers), `scripts/rs-ci-diff` (two steps).

Shape of the port:

- The command runs on one thread with `extract::PATCH_STACK` (1 GiB
  reserved, Go's goroutine limit): `focus` parses whole files of any size
  (a file over 1 MiB is outside the index but still focusable).
- Output is buffered and written at exit, so Go's `os.Exit` in the middle of
  a batch (a file that cannot be read while rendering) is an early `Err`.
- **Hand-off instead of a lossy answer.** This port keeps paths as Strings.
  An argument, the cwd, an index path or a dirty-tracker path that is not
  UTF-8 makes the whole command go to Go (`handoff::hand_off` with the same
  argv) before anything is printed; the index stays shared, so Go finds it
  fresh. Likewise if no 1 GiB-stack thread can start.

## Verification (rsdiff: Go vs `RNAV_RS_NATIVE=<cmd>`, stdout+stderr+exit, separate homes)

Lists in `rust/rsdiff/`:

- `readcmd.txt`: arg handling for any corpus (unknown flags, missing
  values, `--`, `-`, bad regexes, `--pad` forms incl. `''`, `+2`, overflow,
  help forms, empty and colon-only targets, Windows drive addresses,
  absolute and missing paths, `.`/`..`/`/`).
- `readcmd-synthetic.txt` on `mkcorpus-readcmd.sh`'s corpus: all 16
  languages with containers/members/receivers, CRLF, no trailing newline,
  empty file, non-UTF-8 bytes in source and names, Kelvin sign and long s
  (case folding in `--kind`, `--lang`, lookups), the 100-line outline floor
  (100 vs 101 lines), a 300-line function (file:N past the 120-line rule),
  a 1.2 MiB file (not indexed, still focusable), a minified JS line, YAML and
  ERB addresses (quoted labels, suffixes, ambiguity), ignored, untracked and
  nested-repo files, a symlink, a directory named `dir.go`, names with
  spaces, `:` and `[]`, file:N/range edge numbers (0, -1, +3, 007, i64 max
  and overflow, reversed, `3--1`), `--pad` up to i64 max, batches with
  failures, subdirectory cwds (`@go`, `@go/sub`), `./`, `go/../go`, `//`,
  `../<repo>/…`, paths outside the repo.
- `readcmd-dirty.txt` on the same corpus built `--big` (27 MiB of noise:
  a 35 MB index, past the 32 MiB deferral threshold): edits, a new file, a
  deleted file and a dirty YAML file land in the dirty tracker; then
  `orient`/`focus` must re-parse them (symbolsWithDirty, ResolveSymbol's
  fallback, receivers on dirty symbols); a second round, a commit, a file
  name that is not UTF-8 (Rust hands off), and the restore.
- `readcmd-rnav.txt`, `readcmd-kubernetes.txt`: names of those trees, with
  dirty-tracker edits on kubernetes.
- `gen_readcmd.py <corpus> <files> <seed>`: random commands from the
  corpus's own symbols (the parsers crate's `symdump`), sampled round-robin
  over extensions: every symbol of each sampled file (up to 60) by
  file:Symbol, plus bare names, Container:member, file:N, ranges, spans,
  `--pad`, typos (did-you-mean), bad line numbers, orient by name and with
  every filter, `--address`, batches with a bad target, `./` and `../<repo>/`
  paths and subdirectory cwds.

| corpus | lists | commands | identical |
|---|---|---:|---|
| this repo | readcmd + readcmd-rnav | 97 | all |
| this repo | gen_readcmd 60 files seed 1; 200 files seeds 2, 3, 4 | 1,397 + 4,962 + 5,109 + 5,107 | all |
| synthetic (`--big`) | readcmd + readcmd-synthetic + readcmd-dirty | 451 | all |
| polyglot (16 repos, all 16 parser languages; below) | readcmd + gen_readcmd 400 files seed 11 | 17,060 | all |
| kubernetes (32k files, 55 MB index) | readcmd + readcmd-kubernetes (dirty-tracker edits) + gen_readcmd 150 files seed 21 | 5,641 | all |
| vscode (TS/JS, Rust cli) | readcmd + readcmd-vscode (dirty-tracker edits) + gen_readcmd 150 files seed 31 | 4,963 | all |
| this repo, one shared RNAV_HOME | readcmd + readcmd-rnav + seed 1 | 1,494 | all |
| synthetic `--big`, one shared RNAV_HOME | readcmd-synthetic + readcmd-dirty | 386 | all |
| `scripts/rs-ci-diff` (all steps) | as CI runs it: orient/focus add 1,064 + 451 commands | — | all passed |

Total: about 46,000 command runs, zero diffs. Gates: `go test ./...`,
`go vet`, gofmt, `cargo fmt --check`, `cargo clippy --all-targets -D
warnings`, `cargo test`, full `scripts/rs-ci-diff` (now ~2.5 min here,
from ~1: the two orient/focus steps, mostly the 35 MB index builds).

Polyglot corpus: shallow clones, `.git` removed, one new repo: go-chi/chi
(Go), psf/requests (Python), sindresorhus/ky (TS), expressjs/express (JS),
google/gson (Java), square/okhttp (Kotlin, Java), com-lihaoyi/os-lib
(Scala), nvim-lua/plenary.nvim (Lua), zigtools/zls (Zig), jbogard/MediatR
(C#), apple/swift-argument-parser (Swift), slimphp/Slim (PHP), fmtlib/fmt
(C++), DaveGamble/cJSON (C), BurntSushi/ripgrep (Rust), rails/rails (Ruby,
ERB, YAML). All corpora were outside the repo and deleted at the end.

Also checked by hand: with `RNAV_GO=/nonexistent` both commands answer
(nothing is handed to Go), and on the `--big` corpus the tracker holds the
edited Go and YAML files while the outputs match.

## Go behaviour matched (not fixed; logged here)

1. **Dirty YAML/ERB files show up repo-wide.** `symbolsWithDirty` re-parses
   every file in the dirty tracker with `parseFile`, file-scoped ones
   included, so after an edit that a tick deferred, `orient --lang yaml`
   lists `jobs.added.steps…` keys although a clean YAML file never appears.
2. **Receivers exist only for dirty files.** Index symbols carry none, so
   `orient` shows `Server.Dirty1` for a method in a dirty file and `Close`
   for the same in a clean one; `orient --address Server.Dirty1` finds
   nothing (it matches bare names); memberSymbol's repo-wide fallback
   (`s.Receiver == parent.Name` over SearchSymbols) can only ever match a
   dirty file's symbol.
3. **A clean definition hides a dirty one.** ResolveSymbol's index path
   drops dirty files' entries; if any clean entry remains it answers from
   those and never parses the dirty file, so `focus Server` lists every
   other `Server` and not the one in the edited file.
4. **Ghost filtering shifts posting IDs.** `loadSymbolIndexCached` drops
   symbols whose end is past their file's size, then QuerySymbolsWithIDs
   indexes that shorter table with the unfiltered posting IDs. The name
   check hides most of it. Ported literally.
5. **EqualFold quirks.** Two invalid UTF-8 bytes fold together (both are
   RuneError); `İ` lowers to `i` but does not fold with it.
6. **Signatures go by the case-sensitive extension.** `.GO`, `.pyi`,
   `.mjs`, `.cs`, `.kt`, `.swift`, `.scala`, `.lua`, `.rb` all get the
   symbol's first line.
7. `focus --pad ''` is no pad; `--pad` as the last argument is reported as
   an unknown flag; a `file:N` whose symbol spans 120+ lines prints N±10.

## Not matched, by design

- **Go's map order.** parseCandidateFiles and parseAll return a Go map,
  iterated in random order. It only shows when a name is found by a live
  parse (not the index) in more than one file: then Go's ambiguity ballot,
  and a fallback SearchSymbols cut at 50, come out in a different order on
  each run. Rust takes those files in path order. Such a name exists only
  in dirty files (or in a repo with no symbol index); no list contains one.
- **EqualFold** without Go's fold tables: two runes fold when Go's ToLower
  agrees or both upper-case to one rune, except i/İ/ı. Exact for ASCII,
  ſ, K, the Greek variants and every orbit checked; a rune whose orbit
  differs between Go's Unicode 15 and Rust's tables could differ. It matters
  only for `--kind`/`--lang` and ResolveSymbol's fallback.
- **Paths that are not UTF-8**: handed to Go (above), not ported.

## Benchmarks

`rust/bench_readcmd.py`: warm (index built, walk stamp touched before every
run, so both take the read-only fast path), one shared RNAV_HOME, Go and
Rust interleaved, outputs compared on every run. Linux arm64, 2 vCPU.
Wall ms, median of 15 (21 on this repo); RSS in MB (12 is the harness's
floor: a forked child starts with Python's high-water mark).

kubernetes (55 MB index, 364k symbols):

| command | Go | Rust | Go/Rust | Go RSS | Rust RSS |
|---|---:|---:|---:|---:|---:|
| `orient syncLoop` | 101.3 | 42.9 | 2.36 | 60 | 47 |
| `orient Run` | 54.7 | 21.3 | 2.57 | 53 | 47 |
| `orient Pod --kind struct --in staging` | 125.8 | 58.4 | 2.15 | 67 | 50 |
| `orient` (all 364k symbols) | 5,843.8 | 983.6 | 5.94 | 361 | 341 |
| `orient --address syncPod` | 329.9 | 177.9 | 1.85 | 237 | 143 |
| `focus pkg/kubelet/kubelet.go` (outline) | 13.6 | 2.6 | 5.17 | 12 | 12 |
| `focus pkg/kubelet/kubelet.go:Run` | 2.8 | 2.3 | 1.23 | 12 | 12 |
| `focus Kubelet:syncLoop` | 45.9 | 18.0 | 2.55 | 53 | 47 |
| `focus syncLoop` | 43.5 | 16.7 | 2.60 | 53 | 47 |
| `focus pkg/kubelet/kubelet.go:1500` | 3.0 | 2.4 | 1.23 | 12 | 12 |
| `focus zzNoSuchSymbol` | 95.8 | 97.3 | 0.99 | 163 | 168 |
| `focus pkg/kubelet/kubelet.go:Runn` (did-you-mean) | 2.8 | 2.4 | 1.21 | 12 | 12 |

vscode (234k symbols):

| command | Go | Rust | Go/Rust |
|---|---:|---:|---:|
| `orient dispose` | 40.5 | 14.7 | 2.76 |
| `orient ExtensionHostManager` | 65.9 | 25.2 | 2.62 |
| `orient dispose --kind method --in src/vs/base` | 79.7 | 38.1 | 2.09 |
| `orient` | 2,580.3 | 524.5 | 4.92 |
| `orient --address dispose` | 272.2 | 145.0 | 1.88 |
| `focus src/vs/base/common/lifecycle.ts` | 8.8 | 2.8 | 3.20 |
| `focus …/lifecycle.ts:DisposableStore` | 2.0 | 1.7 | 1.22 |
| `focus DisposableStore:add` | 53.6 | 11.9 | 4.49 |
| `focus DisposableStore` | 51.5 | 13.8 | 3.72 |
| `focus …/lifecycle.ts:200` | 2.2 | 1.6 | 1.37 |
| `focus zzNoSuchSymbol` | 84.7 | 74.4 | 1.14 |

This repo (7.5k symbols): every command 1.3–1.6× (2–3 ms against 3–4 ms),
bare `orient` 4.3× (17 ms against 75 ms), an outline 3× (2 ms against 6 ms).

Honest reading: Go is already fast at what agents call most (a file
outline, file:Symbol, file:N: 2–14 ms), and Rust saves a millisecond or a
few there. The gain is in what touches the whole symbol table (name
lookups, bare names, Container:member: 2.5–4.5×; full listings: 5–6×).
`focus <name the index lacks>` is at parity: both load the whole index
(`IndexedPaths`) and content-check candidates to say "not found"; a cheaper
equivalent of that check is possible but was left Go-shaped. A first cut
of `--address` was no faster than Go (it joined and cleaned a path per
symbol); joining once per file fixed that.

## Left for later

- `NATIVE` stays empty (the parent flips it).
- `readcmd.rs` duplicates small helpers of `files.rs` (getwd, repo_root,
  rel, in_scope, match_glob, normalize_root): files.rs belongs to step 2b
  in this round, so they were not made shared; they merge when both land.
- ResolveSymbol's fallback reads candidate files one at a time (Go uses 8
  workers); it runs only for names the index does not have.
