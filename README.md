# rnav

rnav is a command-line tool for reading and editing code. I built it for AI coding agents, though it works fine typed by hand.

Agents lose a lot of time on two things: finding the code they need, and changing it without breaking something. Reading whole files to find one function burns context, and editing by pasting text back is error-prone. rnav gives the agent outlines, single symbols and precise search hits to read, and it applies edits only when they match the file exactly. It supports 16 languages and needs no language server, build step or configuration.

## Why it works this way

A lot of code tooling tries to understand what code means, using language servers, type checkers and reference graphs. That's a lot of machinery, it's slow to start, and it tends to break on reflection, macros, generated code and dynamic dispatch.

rnav doesn't try to understand code. The agent is already good at that. rnav handles the mechanical parts: searching text, outlining files, finding symbols and writing edits safely. The agent decides what the code means.

Renaming is a good example. Say a function is used in 80 places. rnav lists all 80, numbered, and the agent replies with a `1` or `0` for each one. rnav changes the ones marked `1`, refuses if any file changed in the meantime, and can run your build afterwards. The agent gets the whole rename done in one turn.

## Install

```sh
git clone https://github.com/jordw/rnav
cd rnav
make install
```

This puts `rnav` in `~/.local/bin` and adds a short block of instructions to `~/.claude/CLAUDE.md` so Claude Code knows to use it. I kept the block short because it's loaded every session. The rest is available through `rnav help <topic>`.

Other options:

```sh
rnav install --target <path>   # write the instructions to a different file
rnav install --print           # show the instructions without writing them
make uninstall                 # undo the install
go build -o rnav .             # just build the binary (needs Go 1.24+)
```

## Quick start

```sh
rnav orient                              # list every symbol in the repo
rnav orient Parse                        # find symbols named like "Parse"
rnav focus internal/plan/plan.go         # outline a file
rnav focus internal/plan/plan.go:Rename  # read one function
rnav focus Rename                        # find a symbol by name and read it
rnav files "TODO"                        # search file contents
rnav refs Rename                         # find where a symbol is used
```

The first time you run rnav in a repo it builds a small index under `~/.rnav/`. It's quick after that.

You can run rnav from any directory in a repo. Commands always cover the whole git repository, so a rename started in a subdirectory still finds everything. Paths you type are relative to your current directory, and paths rnav prints are relative to the repo root. If you mistype a flag you'll get an error rather than having it silently ignored.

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

`refs` finds uses of a symbol and says whether each one is in code or just in a comment or string.

`files` and `refs` also mark hits that sit inside a loop, like `[in loop: .each L42]`. This covers `for` and `while` loops, Ruby blocks on methods like `each`, `map` and `times`, and JavaScript `.forEach` and `.map` callbacks. Add `--in-loop` to see only those hits. I use it to look for N+1 queries:

```sh
rnav files '.comments' --in-loop
```

`changed` tells you which functions, methods and classes were added, removed or modified in each file:

```sh
rnav changed                 # working tree vs HEAD
rnav changed --since <rev>   # everything since a revision, including uncommitted work
rnav changed <rev>           # a single commit
rnav changed a..b            # a range
```

Removed symbols show where they used to live (`was <rev>:path:line`), and symbols that moved between files are linked. Each added or modified line ends with an address you can pass straight to `focus`. Files rnav can't parse are listed with their line counts. Use `--in <path>` to narrow it down or `--json` to get output for scripts.

## Editing code

Every edit has two steps. `plan` shows you what would change without touching anything, and `commit` makes the change.

For edits that touch many places (`rename` and `drop --match`), `plan` prints a numbered list and you vote on which entries to change. rnav remembers the list it showed you. If a file changes before you commit, so the list would come out differently, `commit` refuses and asks you to plan again. That way your votes never get applied to the wrong lines. You don't have to do anything to turn this on.

### Rename

```sh
rnav plan   rename OldName --to NewName
rnav commit rename OldName --to NewName 1101 --verify
```

`plan` lists every place the name appears. Code comes first, and mentions in comments and strings follow in a separate section at the end. Each entry marks the exact occurrence it refers to, like `return «Foo»() + Foo()`, so two hits on the same line get two separate votes.

The `1101` is the vote: one digit per entry, `1` to change it and `0` to leave it. The rules:

- You have to vote on every code entry. If the mask is too short, too long, or has anything other than `1` and `0`, nothing is written.
- You can stop before the comment and string section, and those entries are left alone. If you do want to change some of them, or one of them is actually code that got misfiled, just keep voting.
- If you leave the mask off, every entry is changed.

`--substring` also matches the name inside longer identifiers and in different cases, so renaming `foo` can catch `fooBar`, `FooBar` and `FOO_BAR`. It casts a wide net, so read the list carefully and vote `0` on anything that shouldn't change.

### Replace, drop and create

Smaller edits don't need a vote:

```sh
rnav commit replace --in file.go --old 'x' --new 'y'   # find and replace in one file
rnav commit replace --in file.go:20-25 --new '...'     # rewrite some lines
rnav commit drop    --in file.go:20-25                 # delete some lines
rnav commit create  path/new.go --content '...'        # create a file
```

The `--old` text has to appear exactly once. If it shows up in more than one place, rnav lists the matches and doesn't write anything. Include more surrounding text to make it unique, or pass `--all` if you really do want every match changed.

To make several edits at once, or when your text has lots of quotes and `$` signs, you can send conflict-marker blocks through a heredoc. You don't need to escape anything. The blocks are applied in order, and if any of them fails to match, none of them are applied.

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

Each entry is the whole line. If the line opens a bracket it doesn't close, the entry runs to the end of the statement. Entries that overlap are merged, and matches inside comments and strings go in the section at the end.

### Config values

`set` changes one value in a JSON or YAML file. It only rewrites the value itself, so your indentation, key order, quoting and comments stay exactly as they were. Loading the file in a script and dumping it back out would reformat the whole thing.

```sh
rnav plan   set cf.json DistributionConfig.HttpVersion http2and3
rnav commit set deploy.yml on.push.branches '[master]'
rnav commit set deploy.yml 'jobs.deploy.steps[Verify rollout].run' 'make verify'
rnav commit set deploy.yml env.LEGACY_FLAG --delete
```

Paths use dots between keys and `[n]` for list positions. Put quotes around keys that contain dots or spaces, as in `a."b.c"` or `a["b.c"]`. In YAML you can also pick a list item by its `name:`, which is the same address `focus` shows.

Values are read as JSON or YAML, so `true`, `42` and `[a, b]` keep their types. Use `--string` if you want the value stored as text.

If the last key in the path doesn't exist, rnav adds it next to its siblings. `--create` will also add any missing parent keys. Any other missing key is an error, and the message lists the keys that do exist at that level.

## Checking your edits

Add `--verify` to a commit and rnav runs a check once the edit is written. It uses the first of these it finds:

1. a `.rnav/verify` script in the repo
2. the `$RNAV_VERIFY_CMD` environment variable
3. `go vet`, if it's a Go module

If there's nothing to run, the edit is still written, rnav exits with code 3, and it suggests a command based on what it sees in the repo (Rails, rspec, npm, cargo, pytest, `make test` and so on). Run `rnav verify --save` to accept the suggestion. On a big test suite, `--verify=related` runs only the tests that map to the files you changed.

A failed check doesn't undo the edit. rnav does a few things to make the failure easier to deal with:

- When the log mentions a `file:line` in your code, rnav prints it as a `file:Symbol` address along with the source line, so you can go straight to `focus`.
- If the check itself modifies tracked files (a test run that regenerates `db/structure.sql`, or a formatter), rnav warns you so those changes don't end up in your commit by accident.
- If you edit a generated file, like a lock file, a schema dump or anything with a `DO NOT EDIT` header, you get a warning at plan and commit time.

Exit codes:

| Code | Meaning                                               |
| ---- | ----------------------------------------------------- |
| 0    | applied                                               |
| 1    | no match, or refused (ambiguous match, stale plan)    |
| 2    | bad input or unknown flag, nothing applied            |
| 3    | applied, but there was no check to run                |

## How edits are written

All edits go through the same code path. rnav works out the exact bytes to change and takes a checksum of each file. It only writes if every checksum still matches; if not, it stops and asks you to plan again. It keeps backups while writing and reads each file back afterwards to make sure the write worked.

There is one gap. An edit across several files is safe for each file, but the files aren't written as a single transaction. If rnav crashed halfway through, some files could be changed and others not.

## Languages

C, C++, C#, Go, Java, JavaScript, Kotlin, Lua, PHP, Python, Ruby, Rust, Scala, Swift, TypeScript and Zig. Each has a hand-written parser. rnav doesn't do type analysis; that's left to the agent.

YAML and ERB files get simpler outlines, enough to give config and templates addresses like `deploy.yml:jobs.deploy.steps[Verify rollout]` or `show.html.erb:content_for:sidebar`. These names only mean something within their own file, so you can use them to read and edit but they don't show up in repo-wide symbol search.

rnav knows about languages, not frameworks. It does pick up general language conventions, though. In Ruby, a call in a class body whose first arguments are symbols, like `has_many :photos`, `delegate :url, to: :image` or `const :id, Integer`, usually declares those names. rnav indexes them as `declared` symbols, so `orient` and `focus` can find them. `refs` labels these lines `decl` instead of `def`, because the same pattern is sometimes just a reference, as in `before_action :authenticate`. For templates referenced by a string (`render 'shared/photo'`) and for routes, use `files`. That works the same way whatever framework you use.

## Status

rnav works, it has tests for every language, and I use it to develop rnav itself. It's still a one-person experiment and not a finished product.

It isn't a language server or a type checker, and it isn't meant to run refactors unattended in CI. It finds code and edits it, and it relies on the agent to understand it. The places where that approach falls short, such as names that only appear through reflection or macros and the lack of atomic writes across files, are written up in [DESIGN.md](DESIGN.md).

## More

- [DESIGN.md](DESIGN.md) explains the design and the reasoning behind it.
- [AGENTS.md](AGENTS.md) is the cheat sheet rnav gives to agents.
- [experiments/vote/](experiments/vote/) has the measurements the design is based on.
- `rnav help <topic>` has details on focus, search, replace, rename, drop, set, changed and verify.

## License

MIT. See [LICENSE](LICENSE).
