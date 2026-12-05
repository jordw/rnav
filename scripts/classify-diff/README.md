# Classifier differential checks

rnav's comment/string classifier (`internal/refs/classify.go`) decides which
occurrences of a name are code. These scripts compare it, file by file, with a
real lexer for the language. They are opt-in: they need a toolchain and a
corpus, so they are not part of `go test`.

| Language | Reference | How |
| --- | --- | --- |
| Go | `go/scanner` | a regular test, `TestClassify_GoScannerDiff`, over `$GOROOT/src` (skipped if absent) |
| Python | `tokenize` (3.12+ for PEP 701 f-strings) | `./classify-diff.sh python [dir]` |
| JS/TS | the TypeScript compiler's parser (installed once with npm) | `./classify-diff.sh ts <dir>` |

```sh
scripts/classify-diff/classify-diff.sh python                    # the python3 stdlib
scripts/classify-diff/classify-diff.sh python ~/src/django
git clone --depth 1 https://github.com/microsoft/vscode /tmp/vscode
MAX_FILES=100000 scripts/classify-diff/classify-diff.sh ts /tmp/vscode
```

`MAX_FILES` (default 2000) samples the corpus evenly. Each run checks that every
identifier byte is code, every comment/string byte is not, and no literal is
left open in a file the reference lexer accepts. It prints mismatches grouped by
kind with samples, then the files involved, and exits 1 if there are any.

The Go side is `TestClassifyDump` in `internal/refs`, which writes the
classifier's ranges as JSON lines when `RNAV_CLASSIFY_DUMP` names a list of
files; the scripts drive it.

## Last results (2026-12-05)

- Go, all 7115 files of go1.24.4 `src`: clean.
- Python 3.12 stdlib (571 files) and dist-packages (739): clean.
- TS/JS, all 16661 parseable files of microsoft/vscode: 62 files differ, all
  `.tsx` with prose in JSX text — a `"`, backtick or `//` between tags opens a
  string or comment. Known limit: the classifier has no JSX grammar (a name
  followed by `'`, as in `don't`, is handled).

Rust has no script yet (no lexer available here); `rustc -Z unpretty` or
`proc-macro2` would be the reference.
