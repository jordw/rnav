# rnav

**Code navigation and editing for AI coding agents.**

Agents lose time in two places: finding the code they need, and changing it without breaking anything. Reading whole files to find one function burns context, and pasting text back to edit it invites mistakes.

rnav gives the agent a better pair of tools:

- **Read precisely.** Outlines, single functions and search hits, instead of whole files.
- **Edit safely.** rnav checks source hashes before writing, publishes each file atomically and keeps backups during multi-file edits.

It's one fast binary. It supports 16 languages and needs no language server, build step or configuration.

## Why it's built this way

Most code tools try to understand code with language servers and type checkers. That machinery is heavy, slow to start, and breaks on macros, reflection and generated code.

rnav doesn't try to understand your code; the agent is already good at that. rnav does the mechanical work: searching, outlining, finding symbols, and writing edits safely.

Renames show how this plays out. If a function is called in 80 places, rnav lists all 80, numbered. The agent votes `1` or `0` on each, and rnav changes exactly the ones marked `1`. The whole rename takes one turn, and nothing gets touched by accident.

## Filter calls and edit arguments

```sh
rnav orient Fetch --package ./client
rnav refs Fetch --aliases --json
rnav refs Fetch --receiver api --import example.org/project/client
rnav plan argument Fetch --package ./app --import example.org/project/client --index 1 --replace 30
rnav commit argument Fetch --package ./app --import example.org/project/client --index 1 --replace 30 --verify
```

`--package` selects Go files directly in a directory, including same-package
tests and excluding external test packages. It skips subdirectories and ignores
build constraints. `--receiver` matches an immediate identifier like `api` in
`api.Fetch()`. Filters can be combined.

`--aliases` lists import-qualified Go selectors. `--import` selects one exact
Go import path. Confidence is `explicit` for aliases and `inferred` for qualifiers
guessed from the final path segment. The scanner skips blank and dot imports
and recognizes common local shadows. Unusual package names, complex scopes
and escaped paths can defeat these lexical hints.

Argument indexes start at zero. Use `--insert TEXT` before an index or append
at the argument count. Use `--drop` to remove an argument. Preview first.
Each invocation scans the current tree. A bad index, unbalanced call or
overlapping edit rejects the transaction. Verification runs after writing
and leaves edits in place on failure. Run `rnav help argument` for usage.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/jordw/rnav/main/install.sh | sh
```

That's it. The script installs `rnav` to `~/.local/bin` and tells your agent (Claude Code) how to use it. Already have Rust? `cargo install --locked --git https://github.com/jordw/rnav rnav` works too; then run `rnav install`.

## A quick tour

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

Every edit has two steps: `plan` previews the change and `commit` applies it.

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

Add `--verify` to any commit, and rnav runs your build or tests afterwards. It uses `.rnav/verify` if the repo has one, then `$RNAV_VERIFY_CMD`, then `go vet` for Go modules. Errors come back as addresses you can `focus` on. If there's nothing to run, `rnav verify --save` picks a sensible command for the repo.

Exit codes:

| Code | Meaning |
| ---- | ------- |
| 0 | applied |
| 1 | no match, refused, or the check failed |
| 2 | bad input, nothing applied |
| 3 | applied, but there was no check to run |

`rnav help <topic>` covers every command and flag in detail: focus, search, replace, rename, drop, set, changed and verify.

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

In 96 Go migration trials, the Python SDK and baseline each passed 24/24.
The SDK used 78 tool calls, baseline used 98, and the CLI used 152. On the
synthetic Python migrations, baseline passed all 15 runtime checks and the SDK
passed 14. The [results](scripts/bench/results.md) cover all four workflows,
including ripgrep, and explain the limits of these comparisons.

Run the [small source tasks](scripts/bench/README.md) or reproduce the
[Go and Python migrations](scripts/bench/migrations.md).

## More

- [DESIGN.md](DESIGN.md): how rnav works inside, with per-component notes in [docs/design/](docs/design/README.md)
- [AGENTS.md](AGENTS.md): the cheat sheet rnav gives to agents
- [CONTRIBUTING.md](CONTRIBUTING.md): building and testing rnav
- [docs/history.md](docs/history.md): the original design notes and measurements

## License

MIT. See [LICENSE](LICENSE).
