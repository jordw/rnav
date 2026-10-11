# rnav eval corpus

A build-based rename-correctness eval that compares rnav with the way an agent renames without it: `rg -lw` to find the files, then a word-bounded find-and-replace. Each target is renamed, the project is built, and the rename is reversed. A target passes when the renamed project builds and the reverse rename restores the original tree byte for byte.

## What's here

| Path | Contents |
| --- | --- |
| `fixtures/` | 213 small, self-contained projects in the rnav repo, each built around one rename hazard: macros, function pointers, overloads, enums, re-exports, duck typing and so on |
| `repos.json` | 14 large real repositories, one per language family: linux, vscode, kubernetes, pytorch, rails, tokio, react, spring-framework, laravel, vapor, roslyn, kotlin, neovim and zig |
| `tuples/correctness/<lang>.txt` | rename targets, one per line: `label\|repo\|file:Symbol\|new_name\|build_cmd` |
| `setup.sh` | shallow-clones the real repos into a throwaway directory |
| `rename_correctness.sh` | runs the targets with one tool and scores them |
| `compare.sh` | lines up an rnav run and a ripgrep run, target by target |

The fixtures run quickly and need only each language's compiler. The real repos are stress tests: they need tens of GB of clones, extra toolchains and some one-time setup (below).

## Running it

```sh
cd scripts/eval

# fixtures and rnav's own Go code; no clones needed:
./rename_correctness.sh

# clone the real repos (into $RNAV_EVAL_CORPUS, default ~/.cache/rnav-eval-corpus):
./setup.sh                 # all of them
./setup.sh tokio react     # or a subset

# one language, or a few:
EVAL_LANGS='go rust ts' ./rename_correctness.sh
```

To compare the two tools, run the eval once with each and line the results up:

```sh
EVAL_TOOL=rnav ./rename_correctness.sh > rnav.log
EVAL_TOOL=rg   ./rename_correctness.sh > rg.log    # needs ripgrep
./compare.sh rnav.log rg.log
```

`compare.sh` prints every target where the two tools disagree, then pass counts per language. Its "rg extra rewrites" column counts the occurrences ripgrep changed beyond rnav's on targets both renamed cleanly: mostly comments and strings, which a build can't judge.

Targets whose repo isn't cloned, or whose toolchain isn't installed, are reported as SKIP. So is any target whose build fails on the untouched tree, since that points at the environment rather than the rename.

The clones live in `~/.cache/rnav-eval-corpus`, away from your project tree; set `RNAV_EVAL_CORPUS=/path` to keep them elsewhere. Avoid `/tmp`: macOS deletes files there after a few idle days, which empties the clones and everything installed on top of them.

## How a target is scored

For each target the harness creates a disposable git worktree of the repo, so the clone itself is never modified. Then `EVAL_TOOL` decides how the rename is made:

- `rnav` (the default) plans the rename and votes `1` for every code candidate, leaving the comment and string candidates alone. That's the vote an agent gives when every code site is real.
- `rg` lists the files with `rg -lw -F Old` and replaces every word-bounded hit in them, comments and strings included. Fixture targets are limited to their own fixture directory with `--in`, and rnav's own targets to `internal/`.

| Column | Meaning |
| --- | --- |
| result | `PASS` if the build command succeeds after the rename. `FAIL` is definitive: the rename missed a reference or hit a wrong one. A PASS is strong but not conclusive, since renaming the wrong symbol consistently everywhere also builds (DESIGN.md §10.2). |
| rt | Round trip. The harness renames the new name back to the old one and requires the tree to match its pre-rename state exactly. This catches span drift or comment damage that still compiles. |
| grep | How many fewer word-bounded `git grep` hits the old name has after the rename. Informational; comment and string mentions stay, so they aren't counted. |
| files | Files changed by the rename. |

A plan that offers a file git ignores (build output, vendored dependencies) is a `FAIL`, or `RT_IGN` on the reverse rename. rnav should never offer such files.

Voting for every code candidate only gives the right answer for names with a single meaning. That's why every target here is unique across its repo or isolated in its own fixture. For ambiguous names the agent's vote decides; `experiments/vote/` measures that.

## Writing targets for the real repos

- Every word-bounded code occurrence of the old name in the whole repo must refer to the target symbol. Check with `rnav plan rename Old --to New` in the clone, which changes nothing.
- The new name must not occur anywhere in the repo.
- `build_cmd` runs from the worktree root and must pass on the untouched tree. Use the cheapest check that would actually fail on a missed reference: a syntax check isn't enough.
- The harness detects the toolchain from the first word after the last `&& ` in `build_cmd`.
- The worktree has none of the clone's untracked dependencies. `build_cmd` can reach them through `$EVAL_SRC`, the path of the clone.
- Some renames can't pass because the language ties names to file names, and rnav doesn't move files: public top-level Java classes, PSR-4 autoloaded PHP classes and Python module names. Avoid those targets.

## One-time setup for the real repos

Run `./setup.sh` first. These steps are only needed for the repos listed; tokio, kubernetes, linux and kotlin need nothing beyond their toolchains (Rust, Go, a C compiler with bison and flex, `kotlinc`). The commands assume Homebrew on Apple Silicon.

```sh
C=${RNAV_EVAL_CORPUS:-~/.cache/rnav-eval-corpus}

# vscode: Node 22 or newer
(cd $C/vscode && npm ci --ignore-scripts && node build/npm/electronTypes.ts)

# react: about 8 minutes
(cd $C/react && npx -y yarn@1.22.22 install --frozen-lockfile --ignore-scripts --ignore-engines)

# pytorch: Python dependencies in an untracked directory inside the clone
(cd $C/pytorch && python3 -m pip install --target .eval-pydeps pyyaml typing_extensions pyflakes expecttest)

# rails: Ruby 3.3.5 or newer (macOS ships 2.6); about 7 minutes
brew install ruby
(cd $C/rails && PATH=/opt/homebrew/opt/ruby/bin:$PATH BUNDLE_PATH=$PWD/.eval-bundle \
  BUNDLE_WITHOUT='rubocop mdl doc job cable storage db' bundle install)

# laravel
brew install composer
(cd $C/laravel && composer install)

# spring-framework: JDK 25 (or set JDK25_HOME); about 7 minutes cold
brew install openjdk@25
(cd $C/spring-framework && JAVA_HOME=/opt/homebrew/opt/openjdk@25 sh gradlew :spring-context:compileJava)

# vapor: about 6 minutes cold
(cd $C/vapor && swift build)

# roslyn: installs the repo's pinned .NET SDK into its .dotnet/, then fills ~/.nuget
(cd $C/roslyn && ./eng/common/dotnet.sh --version && PATH=$PWD/.dotnet:$PATH DOTNET_ROOT=$PWD/.dotnet \
  dotnet build src/Compilers/Core/MSBuildTask/MSBuild/Microsoft.Build.Tasks.CodeAnalysis.csproj)

# zig: the clone's std needs a matching dev compiler, bootstrapped from its source (~15 minutes)
mkdir -p $C/.zig-dev-src && git -C $C/zig archive HEAD | tar -x -C $C/.zig-dev-src
(cd $C/.zig-dev-src && cc -o bootstrap bootstrap.c && ./bootstrap && mkdir -p bin && ln -sfn ../zig2 bin/zig)

# neovim: the runtime needs a matching dev nvim (needs cmake)
mkdir -p $C/.nvim-dev-src && git -C $C/neovim archive HEAD | tar -x -C $C/.nvim-dev-src
(cd $C/.nvim-dev-src && make CMAKE_BUILD_TYPE=Release)
```

The Java fixtures need a real JDK on PATH; macOS's `/usr/bin/javac` is a stub. With Homebrew: `PATH=/opt/homebrew/opt/openjdk/bin:$PATH ./rename_correctness.sh`.

The zig and neovim dev builds must be redone when those clones' HEAD moves. `setup.sh` clones each repo's default branch at its latest commit, so results can shift between clones.
