# rnav

rnav is a command-line tool that AI coding agents use to read and edit code.

Agents waste time on two things: finding the code they need, and changing it without breaking something. Reading whole files to find one function burns context, and pasting text back to edit it invites mistakes. rnav gives the agent outlines, single symbols and precise search hits to read, and it applies edits only when they match the file exactly. It supports 16 languages and needs no language server, build step or configuration.

## Why it works this way

Most code tooling tries to understand what code means, using language servers, type checkers and reference graphs. That machinery is heavy, slow to start, and tends to break on reflection, macros, generated code and dynamic dispatch.

rnav doesn't try to understand code. The agent is already good at that. rnav handles the mechanical parts: searching text, outlining files, finding symbols and writing edits safely. The agent decides what the code means.

Renaming is a good example. Say 80 places call a function. rnav lists all 80, numbered, and the agent replies with a `1` or `0` for each one. rnav changes the ones marked `1`, refuses if any file changed in the meantime, and can run your build afterwards. The agent gets the whole rename done in one turn.

## Install

rnav is one self-contained binary. Download the archive for your platform, Linux, macOS or Windows (amd64 or arm64), from the [releases page](https://github.com/jordw/rnav/releases), check it against `SHA256SUMS`, unpack it, and put the `rnav` binary in it (`rnav.exe` on Windows) in a directory on your `PATH`. The Linux binaries need glibc 2.17 or later (any mainstream distribution; on Alpine, build from source).

```sh
tar -xzf rnav_vX.Y.Z_linux_amd64.tar.gz
install -m 0755 rnav_vX.Y.Z_linux_amd64/rnav ~/.local/bin/
```

Or build and install it with cargo, from a stable Rust toolchain ([rustup.rs](https://rustup.rs)):

```sh
cargo install --locked --git https://github.com/jordw/rnav rnav             # the latest commit
cargo install --locked --git https://github.com/jordw/rnav --tag vX.Y.Z rnav  # a release
```

This puts `rnav` in `~/.cargo/bin` (make sure it's on your `PATH`).

Then teach your agent to use it:

```sh
rnav install
```

This adds a short block of instructions to `~/.claude/CLAUDE.md` so Claude Code knows to use rnav. Claude Code loads the block every session, so it stays short; `rnav help <topic>` covers the rest. Running `rnav install` again after an upgrade replaces the block in place.

```sh
rnav install --target ~/.codex/AGENTS.md   # write the instructions to a different file
rnav install --print                       # show the instructions without writing them
rnav install --uninstall                   # remove them
rnav version                               # which rnav this is
```

**Windows.** rnav runs natively; paths may be typed with `\` or `/` and always print with `/`. `--verify` runs a `.rnav/verify` script with the `sh` from [Git for Windows](https://gitforwindows.org/); without it, set `RNAV_VERIFY_CMD` to a `cmd.exe` command line instead (`rnav help verify`).

### Building from source

```sh
git clone https://github.com/jordw/rnav && cd rnav
cargo build --release                       # target/release/rnav
cargo install --locked --path crates/rnav   # or install it into ~/.cargo/bin
```

`make install` builds rnav with cargo into `~/.local/bin` (override with `BIN=...`) and runs `rnav install`, also for `~/.codex/AGENTS.md` when `~/.codex` exists; `make uninstall` undoes both. [CONTRIBUTING.md](CONTRIBUTING.md) covers the tests.

## Quick start

```sh
rnav orient                                             # list every symbol in the repo
rnav orient parse                                       # find symbols named like "parse"
rnav focus crates/rnav/src/edit/plan.rs                 # outline a file
rnav focus crates/rnav/src/edit/plan.rs:replace_batch   # read one function
rnav focus replace_batch                                # find a symbol by name and read it
rnav files "TODO"                                       # search file contents
rnav refs replace_batch                                 # find a symbol's uses
```

The first time you run rnav in a repo it builds a small index under `~/.rnav/`. It's quick after that.

You can run rnav from any directory in a repo. Commands always cover the whole git repository, so a rename started in a subdirectory still finds everything. Paths you type are relative to your current directory, and paths rnav prints are relative to the repo root. A mistyped flag produces an error; rnav never ignores it.

## Reading code

`orient` lists symbols. With no argument you get all of them; with a name you get the ones that match. You can filter with `--grep`, `--kind`, `--lang` or `--glob`, and `--address Foo` prints the shortest unambiguous way to refer to `Foo`.

`focus` shows code. What you get depends on what you point it at:

| Target         | Shows                                         |
| -------------- | --------------------------------------------- |
| `file`         | an outline, or the whole file if it's short   |
| `file:Symbol`  | that symbol's source                          |
| `file:10-25`   | those lines                                   |
| `Symbol`       | the symbol, looked up by name                 |
| `Class:method` | a method, found by its class or receiver      |

`files` searches file contents and prints the matching lines. If the pattern looks like a path glob, such as `**/*.go`, it matches filenames instead.

`refs` finds uses of a symbol and says whether each one is in code or only in a comment or string.

`files` and `refs` also mark hits that sit inside a loop, like `[in loop: .each L42]`. This covers `for` and `while` loops, Ruby blocks on methods like `each`, `map` and `times`, and JavaScript `.forEach` and `.map` callbacks. Add `--in-loop` to see only those hits, which is useful for finding N+1 queries:

```sh
rnav files '.comments' --in-loop
```

`changed` tells you which functions, methods and classes you added, removed or modified in each file:

```sh
rnav changed                 # working tree vs HEAD
rnav changed --since <rev>   # everything since a revision, including uncommitted work
rnav changed <rev>           # a single commit
rnav changed a..b            # a range
```

Removed symbols show where they used to live (`was <rev>:path:line`), and rnav links symbols that moved between files. Each added or modified line ends with an address you can pass straight to `focus`. rnav lists files it can't parse along with their line counts. Use `--in <path>` to narrow it down or `--json` to get output for scripts.

## Editing code

Every edit has two steps. `plan` shows you what would change without touching anything, and `commit` makes the change.

For edits that touch many places (`rename` and `drop --match`), `plan` prints a numbered list and you vote on which entries to change. rnav remembers the list it showed you. If a file changes before you commit, so the list would come out differently, `commit` refuses and asks you to plan again. That way your votes never land on the wrong lines. This check always runs; there's nothing to turn on.

### Rename

```sh
rnav plan   rename OldName --to NewName
rnav commit rename OldName --to NewName 1101 --verify
```

`plan` lists every place the name appears. Code comes first, and mentions in comments and strings follow in a separate section at the end. Each entry marks the exact occurrence it refers to, like `return «Foo»() + Foo()`, so two hits on the same line get two separate votes.

The `1101` is the vote: one character per entry, `1` to change it and `0` to leave it. A `?` means you're unsure; rnav leaves that entry alone, like `0`. The rules:

- You have to vote on every code entry. If the mask is too short, too long, or has anything other than `1`, `0` and `?`, rnav writes nothing.
- You can stop before the comment and string section, and rnav leaves those entries alone. To change some of them, or one that's actually code in the wrong section, keep voting.
- If you leave the mask off, rnav changes every entry.

`--substring` also matches the name inside longer identifiers and in different cases, so renaming `foo` can catch `fooBar`, `FooBar` and `FOO_BAR`. It casts a wide net, so read the list carefully and vote `0` on anything that shouldn't change.

### Replace, drop and create

Smaller edits don't need a vote:

```sh
rnav commit replace --in file.go --old 'x' --new 'y'   # find and replace in one file
rnav commit replace --in file.go:20-25 --new '...'     # rewrite some lines
rnav commit drop    --in file.go:20-25                 # delete some lines
rnav commit create  path/new.go --content '...'        # create a file
```

The `--old` text has to appear exactly once. If it shows up in more than one place, rnav lists the matches and doesn't write anything. Include more surrounding text to make it unique, or pass `--all` to change every match.

To make several edits at once, or when your text has quotes and `$` signs, send conflict-marker blocks through a heredoc. You don't need to escape anything. rnav applies the blocks in order, and if any block fails to match, it applies none of them.

```sh
rnav commit replace --in deploy.yml --verify <<'EOF'
<<<<<<< old
      run: make
=======
      run: make build
>>>>>>> new
EOF
```

You can also pass `@path` to `--old`, `--new`, `--content` or `--value` to read the text from a file.

### Delete by match

`drop --match` works like rename, but for deleting. It lists every line containing some text and you vote on which ones to remove:

```sh
rnav plan   drop --match 'debugPrint('
rnav commit drop --match 'debugPrint(' 1101 --verify
```

Each entry is the whole line. If the line opens a bracket it doesn't close, the entry runs to the end of the statement. rnav merges overlapping entries and puts matches inside comments and strings in the section at the end.

### Config values

`set` changes one value in a JSON or YAML file. It only rewrites the value itself, so your indentation, key order, quoting and comments stay exactly as they were. Loading the file in a script and dumping it back out would reformat the whole thing.

```sh
rnav plan   set cf.json DistributionConfig.HttpVersion http2and3
rnav commit set deploy.yml on.push.branches '[master]'
rnav commit set deploy.yml 'jobs.deploy.steps[Verify rollout].run' 'make verify'
rnav commit set deploy.yml env.LEGACY_FLAG --delete
```

Paths use dots between keys and `[n]` for list positions. Put quotes around keys that contain dots or spaces, as in `a."b.c"` or `a["b.c"]`. In YAML you can also pick a list item by its `name:`, which is the same address `focus` shows.

rnav parses values as JSON or YAML, so `true`, `42` and `[a, b]` keep their types. Use `--string` to store the value as text.

If the last key in the path doesn't exist, rnav adds it next to its siblings. `--create` will also add any missing parent keys. Any other missing key is an error, and the message lists the keys that do exist at that level.

## Checking your edits

Add `--verify` to a commit and rnav runs a check after it writes the edit. It uses the first of these it finds:

1. a `.rnav/verify` script in the repo
2. the `$RNAV_VERIFY_CMD` environment variable
3. `go vet`, if it's a Go module

If there's nothing to run, rnav still writes the edit, exits with code 3, and it suggests a command based on what it sees in the repo (Rails, rspec, npm, cargo, pytest, `make test` and so on). Run `rnav verify --save` to accept the suggestion. On a big test suite, `--verify=related` runs only the tests that map to the files you changed.

A failed check doesn't undo the edit, but rnav makes the failure easier to fix:

- When the log mentions a `file:line` in your code, rnav prints it as a `file:Symbol` address along with the source line, so you can go straight to `focus`.
- If the check itself modifies tracked files (a test run that regenerates `db/structure.sql`, or a formatter), rnav warns you so those changes don't slip into your commit.
- If you edit a generated file, like a lock file, a schema dump or anything with a `DO NOT EDIT` header, rnav warns you at plan and commit time.

Exit codes:

| Code | Meaning                                               |
| ---- | ----------------------------------------------------- |
| 0    | applied                                               |
| 1    | no match, or refused (ambiguous match, stale plan); or applied but the `--verify` check failed |
| 2    | bad input or unknown flag, nothing applied            |
| 3    | applied, but there was no check to run                |

## How rnav writes edits

Every edit goes through the same code path. rnav works out the exact bytes to change and takes a checksum of each file. It checks every file first, then re-reads each one and compares its checksum again just before replacing it, so a change made in between stops the edit instead of being overwritten; if anything doesn't match, it asks you to plan again. Each file is written to a temporary file and renamed into place, and rnav keeps a backup of every file it has replaced until the whole edit is done, restoring them if a later file fails.

There is one gap. An edit across several files is safe for each file, but rnav doesn't write them as a single transaction. If rnav crashed halfway through, it could leave some files changed and others not.

## Languages

C, C++, C#, Go, Java, JavaScript, Kotlin, Lua, PHP, Python, Ruby, Rust, Scala, Swift, TypeScript and Zig. Each has a hand-written parser. rnav doesn't do type analysis; the agent handles that.

YAML and ERB files get simpler outlines, enough to give config and templates addresses like `deploy.yml:jobs.deploy.steps[Verify rollout]` or `show.html.erb:content_for:sidebar`. These names only mean something within their own file, so you can use them to read and edit, but repo-wide symbol search doesn't include them.

rnav knows about languages, not frameworks. It does pick up general language conventions, though. In Ruby, a call in a class body whose first arguments are symbols, like `has_many :photos`, `delegate :url, to: :image` or `const :id, Integer`, usually declares those names. rnav indexes them as `declared` symbols, so `orient` and `focus` can find them. `refs` labels these lines `decl` instead of `def`, because the same pattern is sometimes only a reference, as in `before_action :authenticate`. To find templates that code references by string (`render 'shared/photo'`) and routes, use `files`. That works the same way in any framework.

## Status

rnav 1.0 is stable: [STABILITY.md](STABILITY.md) says what every 1.x release keeps working (commands, flags, exit codes, addresses, the vote mask and the `--json` schemas), and [CHANGELOG.md](CHANGELOG.md) records what changed. Scripts that parse rnav's output should use `--json` ([docs/json.md](docs/json.md)); the human-readable output may change in any release. Development on rnav itself uses rnav, and it has tests for every language; [CONTRIBUTING.md](CONTRIBUTING.md) covers building and testing it.

It isn't a language server or a type checker, and it isn't meant to run refactors unattended in CI. It finds code and edits it, and it relies on the agent to understand it. Names that only appear through reflection or macros are found as text, not as symbols, and an edit across several files is not crash-safe as a whole (see above).

## More

- [DESIGN.md](DESIGN.md) explains the design; [docs/history.md](docs/history.md) is the pre-1.0 spec and the reasoning behind it.
- [STABILITY.md](STABILITY.md) is the 1.x compatibility promise; [CHANGELOG.md](CHANGELOG.md) lists releases.
- [AGENTS.md](AGENTS.md) is the cheat sheet rnav gives to agents.
- [experiments/agent/](experiments/agent/) measures what rnav saves an agent; the vote measurements behind the design are in docs/history.md (§10, §12).
- [CONTRIBUTING.md](CONTRIBUTING.md) is how to build and test rnav; [docs/port/](docs/port/README.md) is the history of how rnav became one Rust program.
- `rnav help <topic>` has details on focus, search, replace, rename, drop, set, changed and verify.

## License

MIT. See [LICENSE](LICENSE).
