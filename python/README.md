# rnav for Python

Use Python 3.10+ to filter source snapshots and submit a coordinated edit to
the Rust engine. The Python package has no runtime dependencies. It needs a
matching rnav executable with `batch --json` support.

## Install from this checkout

From the repository root, in an activated virtual environment, run

```sh
cargo build --release --locked -p rnav
python -m pip install ./python
export RNAV_BIN="$PWD/target/release/rnav"
```

For development, set `PYTHONPATH="$PWD/python"` instead of installing the
package. `Repo(".", binary="/path/to/rnav")` overrides RNAV_BIN and PATH.
After installation run your script in the target Git checkout. Paths returned
by the SDK are relative to the repository root, even from a subdirectory.

## Select references locally

```python
from rnav import Repo

repo = Repo(".")
calls = repo.refs("connect").where(
    lambda ref: ref.language == "python" and ref.is_call and not ref.is_test
)
for ref in calls:
    print(ref.address, ref.col, ref.text)
```

References are lexical. Calls, declarations and definitions can refer to
different symbols with the same name. Inspect the selection before editing.
By default `refs` returns code only. Set `include_noncode=True` to include
comments and strings. Each reference records the source hash, byte offsets, line, column, role,
classification, language and test-file flag. Newer binaries also provide
`kind` (definition, call, import, assignment, reference or noncode), `receiver`,
`scope` (nearest enclosing symbol), and `alias`. `arguments` is `None` when the
occurrence has no parsed call arguments; otherwise it is an immutable tuple of
`(start, end)` byte offset pairs, measured from the beginning of the UTF-8 file.
The SDK requests this syntax metadata when supported and falls back for older
binaries.

## Filter calls and edit arguments

```python
refs = repo.refs("Fetch", package="app", import_path="example.org/project/client",
                 receiver="api")
tx = repo.transaction()
for ref in refs:
    if ref.is_call:
        tx.replace_argument(ref, 1, "30")
print(tx.diff())
```

Use `tx.insert_argument(ref, index, value)` or `tx.drop_argument(ref, index)`
for the other operations. Indexes refer to the original call, starting at zero.
Append at `len(ref.arguments)`. All changes use the reference snapshot hash.
Call `tx.commit(verify=True)` to apply the transaction.

`repo.symbols(package="app")` and `repo.refs(package="app")` take a repository-relative
Go directory. `repo.refs("Fetch", aliases=True)` returns Go import-qualified
selectors with `import_path` and `confidence` (explicit or inferred). Inspect
the lexical matches before applying edits.

## Preview and commit

```python
selected = repo.refs("OldClient").where(lambda r: r.path.startswith("src/"))
with repo.transaction() as tx:
    tx.rename(selected, "NewClient")
    tx.replace("config.toml", 'client = "old"', 'client = "new"')
    tx.create("docs/migration.md", "Use NewClient.\n")
    print(tx.diff())
    result = tx.commit(verify=True)
    print(result.paths, result.count, result.verification.output)
```

The context manager never commits automatically. Omit the explicit commit
for a dry run. `tx.plan()` returns a Plan with paths, edit count and diff.
For one operation use `repo.rename(selected, "NewClient", verify=True)`.
The SDK never stages changes or creates Git commits.

- `tx.replace(ref, replacement)` targets one reference.
- `tx.replace(file_or_path, old, new)` requires one literal match. Set
  `all=True` to replace every nonoverlapping match within that file.
- `tx.drop(symbol)` or `tx.drop("path.py:function")` removes a parser's
  line span and closes the gap. Inspect the diff for decorators, comments
  or other declarations sharing a line.
- `tx.create(path, text)` requires an absent destination and hard-link support.

All operations use original coordinates. Overlapping edits, mixed snapshots
for the same file, stale content and existing create targets are rejected.
A selection guards the files it edits. It does not detect newly introduced
references elsewhere. Re-query after a `StaleSelectionError` and reconsider
which references to select. A failed write triggers rollback. Each file is
published atomically. A crash can leave a partial multi-file edit.

Verification defaults to off. With `verify=True`, the CLI runs one check
after all writes, using the repository hook, RNAV_VERIFY_CMD or Go default.
Use this only with trusted repositories. A `VerificationError` means the edit
landed. Inspect `exc.result.verification` for code 1 (failed) or 3 (no check)
and output. Verify the working tree before retrying a failed request.

## Files and symbols

```python
for symbol in repo.symbols(kind="function"):
    if symbol.line_count > 100:
        print(symbol.address, symbol.name, symbol.line_count)

with repo.transaction() as tx:
    for file in repo.files("src/**/*.go"):
        if file.contains("http.DefaultClient"):
            tx.replace(file, "http.DefaultClient", "client", all=True)
    # Explicitly call tx.plan() or tx.commit() when there are changes.
```

`repo.symbols(path="src/module.py", name="run")` narrows a query. Symbol
queries parse current source and can be expensive across a large tree.
`Symbol.text` and `File.read_bytes()` recheck the snapshot when read.
Use UTF-8 source files and slash paths. Symlinks and paths outside the
repository are unsupported. Each query, plan or commit invokes the executable
once. Filtering, queuing operations and file reads happen locally.
