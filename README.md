# rnav

**Code navigation and editing for AI coding agents.**

Search for a name, then reuse the same selection to edit it. For example,
to change the first argument of calls on `primary` under `src/app`:

```sh
rnav primary.Add --in src/app
rnav primary.Add --in src/app --set-arg 0 50000000 --apply
```

Omit `--apply` to preview the full diff. With it, rnav writes the edits,
shows a sample diff and runs the configured check. Selections are lexical.
Review the matches when a name could refer to several things.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/jordw/rnav/main/install.sh | sh
```

The installer puts rnav in `~/.local/bin` and updates the managed instructions
for Claude Code. To try the current checkout before a release, run
`cargo build --release --locked` and use `./target/release/rnav`.
Run `rnav install --print` to inspect the embedded guide or
`rnav install --target AGENTS.md` to update a project's managed block.
If you already maintain your own instructions, review the printed guide first.

## Search and edit by name

```sh
rnav Fetch
rnav Fetch --calls --in src/app
rnav primary.Add --set-arg 0 50000000
rnav stamp --in src/app --rename eventStamp --apply
```

Bare identifiers search code. Use `rnav query NAME` for command names and
`rnav inspect NAME` for comments and strings. Narrow results with `--defs`,
`--calls`, `--receiver` or `--in`.

Edits preview by default. `--apply` writes and runs the configured verifier.
A failed check leaves edits in place. `--expect N` guards the total number
of selected sites, including declarations. Use `--json` for scripts. See
`rnav help query`.

## Indexing

One- and two-character names such as `i` and `IP` use exact, case-sensitive
entries in the shared search index. If the index is missing, the first short
query can scan immediately while rnav builds it in the background. Longer
names and literal searches keep their usual trigram filtering. Candidate
files are read to check word boundaries and classify each occurrence.
New files and files with changed size or modification time are scanned
even when the index is stale.

## Coordinate edits across files

Use `rnav inspect Fetch` for definitions, nearby source, calls and non-code
matches. Pass several names to inspect related symbols in one invocation.

```sh
rnav commit transform --verify <<'JSON'
[
  {"op":"literal","path":"src/api.rs","old":"fetch(key: &str)","new":"fetch(key: &str, limit: usize)"},
  {"op":"argument","name":"fetch","action":"insert","index":1,"new":"10","filter":{"in":"src/app"},"expect":4}
]
JSON
```

Use `rnav plan transform` with the same input for a diff. All operations address
the original files using repo-relative paths. An unexpected count, missing match
or overlapping edit rejects the transaction. Verification runs after writing
and leaves changes in place on failure. Selections are lexical. See
`rnav help transform` for scoped renames and argument options.

## Filter calls and edit arguments

```sh
rnav refs Fetch --receiver api --in src/app
rnav plan argument Fetch --in src/app --receiver api --index 1 --replace 30
rnav commit argument Fetch --in src/app --receiver api --index 1 --replace 30 --verify
```

`--receiver` matches an immediate identifier like `api` in `api.Fetch()`.
`--in` restricts the search to a file or directory scope. Filters can be combined.

Argument indexes start at zero. Use `--insert TEXT` before an index or append
at the argument count. Use `--drop` to remove an argument. Preview first.
Each invocation scans the current tree. A bad index, unbalanced call or
overlapping edit rejects the transaction. Verification runs after writing
and leaves edits in place on failure. Run `rnav help argument` for usage.

## More navigation and editing commands

You can run rnav from anywhere inside a git repository. The first run builds a small index under `~/.rnav/`, and later runs are fast.

### Reading

```sh
rnav orient parse              # find symbols named like "parse"
rnav focus src/app.rs          # outline a file
rnav focus src/app.rs:main     # read one function
rnav focus src/app.rs:10-40    # read some lines
rnav files "TODO"              # search file contents
rnav files '**/*.rs'           # find files by path
rnav refs parse_config         # find where a symbol is used
rnav changed                   # what you've added, removed or modified
```

Every result is an address like `src/app.rs:42 [main]` that you can pass straight to `focus`.

### Editing

For exact text, file creation and other edits outside the name-based workflow,
use `commit` with `--verify`. Use `plan` for a preview where supported.

```sh
rnav commit replace --in src/app.rs --old 'x' --new 'y'    # replace text
rnav commit replace --in src/app.rs:main --new @-          # rewrite a whole function
rnav commit insert  --after src/app.rs:main --content @-   # add code next to a function
rnav commit drop    --in src/app.rs:20-25                  # delete lines
rnav commit create  src/new.rs --content @-                # create a file
rnav commit set     deploy.yml jobs.build.runs-on ubuntu-latest  # change a JSON/YAML value
```

If the text you want to replace appears more than once, rnav refuses and shows you the matches. For multi-line edits, send conflict-marker blocks through a heredoc. Nothing needs escaping:

```sh
rnav commit replace --in deploy.yml <<'EOF'
<<<<<<< old
      run: make
=======
      run: make build
>>>>>>> new
EOF
```

### Renaming and deleting across the repo

```sh
rnav plan   rename OldName --to NewName       # numbered list of every occurrence
rnav commit rename OldName --to NewName 1101  # change the ones marked 1
```

Code occurrences come first; mentions in comments and strings come after. If any file changes between `plan` and `commit`, rnav refuses, so your votes never land on the wrong lines. `drop --match 'text'` works the same way for deleting lines.

### Checking your work

Add `--verify` to any commit, and rnav runs your build or tests afterwards. It uses `.rnav/verify` if the repo has one, else `$RNAV_VERIFY_CMD`. Errors come back as addresses you can `focus` on. If there's nothing to run, `rnav verify --save` picks a sensible command for the repo.

Exit codes:

| Code | Meaning |
| ---- | ------- |
| 0 | applied |
| 1 | no match, refused, or the check failed |
| 2 | bad input, nothing applied |
| 3 | applied, but there was no check to run |

Start with `rnav help query`. Use `rnav help transform` for transactions,
`rnav help argument` for scoped call edits and `rnav help verify` for checks.

## Languages

C, C++, C#, Go, Java, JavaScript, Kotlin, Lua, PHP, Python, Ruby, Rust, Scala, Swift, TypeScript and Zig, each with its own parser. YAML and ERB files get simpler outlines, so config and templates can be addressed and edited too.

## How safe are edits?

Each file is written to a temporary file and renamed into place, so a file is never left half-written. Before writing, rnav checks that every file still holds exactly what it planned against, and it backs files up until the whole edit has landed. If two rnav processes edit the same file at once, the second waits and then refuses rather than overwriting the first.

Use `commit create` for new paths only. It refuses existing files and symlinks. The filesystem must support hard links.

A crash can leave a multi-file edit partly applied. On write errors, rnav attempts rollback and reports any backups retained for manual recovery.

## Status

rnav 1.x is stable. [STABILITY.md](STABILITY.md) lists what every 1.x release keeps working, and [CHANGELOG.md](CHANGELOG.md) lists what changed. Scripts should use `--json` output ([docs/json.md](docs/json.md)).

rnav isn't a language server or a type checker. It finds and edits code, and relies on the agent to understand it.

## Python SDK

Use the [Python SDK](python/README.md) to filter references locally, preview
changes and apply multiple edits with one verification run. Install from this
checkout with `python -m pip install ./python` and use a matching rnav binary.

```python
from rnav import Repo

repo = Repo(".")
refs = repo.refs("OldClient").where(lambda ref: ref.path.startswith("src/"))
if refs:
    with repo.transaction() as tx:
        tx.rename(refs, "NewClient")
        print(tx.diff())
        # Call tx.commit(verify=True) to apply the reviewed selection.
```

Other language clients can use the [batch JSON protocol](docs/batch.md).

## Benchmarks

The current CLI workflow passed **24/24** Go migration trials in **89 tool
calls**, with a median of 15.8 seconds. The earlier four-way run recorded
152 calls for the previous CLI, 95 for ripgrep and 78 for the Python SDK.
The follow-up changed both the CLI and its prompt. The other workflows
were not rerun. See the [results and limitations](scripts/bench/results.md).

Run the [small source tasks](scripts/bench/README.md) or reproduce the
[Go and Python migrations](scripts/bench/migrations.md).

## More

- [DESIGN.md](DESIGN.md): how rnav works inside, with per-component notes in [docs/design/](docs/design/README.md)
- [AGENTS.md](AGENTS.md): the cheat sheet rnav gives to agents
- [CONTRIBUTING.md](CONTRIBUTING.md): building and testing rnav
- [docs/history.md](docs/history.md): the original design notes and measurements

## License

MIT. See [LICENSE](LICENSE).
