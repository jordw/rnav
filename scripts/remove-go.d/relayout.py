#!/usr/bin/env python3
"""remove-go step 7: rnav reads as a Rust project. Run at the repo root.

  rust/Cargo.toml, Cargo.lock, rustfmt.toml  ->  ./
  rust/crates/                               ->  crates/
  rust/golden/                               ->  golden/
  rust/rsdiff/                               ->  harness/
  rust/README.md, rust/SPIKE-*.md            ->  docs/port/
  rust/bench_*.py                            ->  bench/
  rust/target (build output, untracked)      ->  target/

Then every tracked text file outside the goldens and test inputs has the old
paths rewritten (PATHS), and the files whose depth below the root changed
get their relative climbs fixed (CLIMBS: exact per-file substitutions, each
of which must match, so a moved file the rules no longer fit is an error,
not a silent miss).
"""
import glob, os, re, subprocess, sys

MOVES = [("rust/Cargo.toml", "Cargo.toml"), ("rust/Cargo.lock", "Cargo.lock"), ("rust/rustfmt.toml", "rustfmt.toml"),
         ("rust/crates", "crates"), ("rust/golden", "golden"), ("rust/rsdiff", "harness"),
         ("rust/README.md", "docs/port/README.md"), ("rust/GO-TESTS.md", "docs/port/GO-TESTS.md")]
MOVES += [(p, "docs/port/" + os.path.basename(p)) for p in sorted(glob.glob("rust/SPIKE-*.md"))]
MOVES += [(p, "bench/" + os.path.basename(p)) for p in sorted(glob.glob("rust/bench_*.py"))]

# Text rewrites, in order (regexes). Goldens, corpora and test inputs are
# outputs or inputs frozen as bytes: never rewritten.
PATHS = [
    (r"^\s*working-directory: rust\n", ""),
    (r"\(cd rust && ", "("),
    (r"\bcd rust && ", ""),
    (r"--manifest-path rust/Cargo\.toml ?", ""),
    (r"(?<![\w.-])(?<!\$p/)(?<!gpin/)rust/crates/", "crates/"),
    (r"(?<![\w.-])(?<!\$p/)(?<!gpin/)rust/golden\b", "golden"),
    (r"(?<![\w.-])(?<!\$p/)(?<!gpin/)rust/rsdiff\b", "harness"),
    (r"(?<![\w.-])(?<!\$p/)(?<!gpin/)rust/target\b", "target"),
    (r"(?<![\w.-])(?<!\$p/)(?<!gpin/)rust/README\.md", "docs/port/README.md"),
    (r"(?<![\w.-])(?<!\$p/)(?<!gpin/)rust/GO-TESTS\.md", "docs/port/GO-TESTS.md"),
    (r"(?<![\w.-])(?<!\$p/)(?<!gpin/)rust/(SPIKE-[\w-]+\.md)", r"docs/port/\1"),
    (r"(?<![\w.-])(?<!\$p/)(?<!gpin/)rust/(bench_\w+\.py)", r"bench/\1"),
    (r"(?<![\w.-])(?<!\$p/)(?<!gpin/)rust/Cargo\.(toml|lock)", r"Cargo.\1"),
    (r"(?<![\w.-])(?<!\$p/)(?<!gpin/)rust/rustfmt\.toml", "rustfmt.toml"),
    # os.path.join(..., "rust", "golden", ...) and the like
    (r'"rust", "golden"', '"golden"'),
    (r'"rust", "rsdiff"', '"harness"'),
    (r'"rust", "crates"', '"crates"'),
    (r'"rust", "target"', '"target"'),
]
# golden/'s own code and docs (*.py, *.md) are rewritten; its transcripts,
# corpora and every other frozen byte are not.
# The harness lists (harness/*.txt) are rnav arguments on the corpora: their
# paths name files of the pinned corpus (rnav at PIN, old layout), so they
# are never rewritten either; nor is any line marked `relayout:keep` (a path
# into the pinned corpus inside a script).
SKIP = re.compile(r"^(scripts/remove-go|golden/(?!.*\.(py|md)$)|harness/[^/]+\.txt$|crates/[^/]+/testdata/|docs/history\.md|CHANGELOG\.md|crates/editcore/leanto/)")

# Per-file fixes for relative climbs to the root, one level shorter now:
# (file, old, new). Filled in from the dry run (scripts/remove-go --dry-run).
CLIMBS = [
    # difftest/../../.. was rust/, which the root now stands for: same depth,
    # only rsdiff's new name.
    ("crates/editcore/difftest/oracle.py", '"..", "..", "..", "rsdiff"', '"..", "..", "..", "harness"'),
    ("crates/editcore/gen.sh", 'root="$(cd "$here/../../.." && pwd)"', 'root="$(cd "$here/../.." && pwd)"'),
    ("crates/parsers/diff.sh", 'top=$(cd "$here/../../.." && pwd)', 'top=$(cd "$here/../.." && pwd)'),
    ("crates/refs/diff.sh", 'repo=$(cd "$here/../../.." && pwd)', 'repo=$(cd "$here/../.." && pwd)'),
    ("crates/rnav/build.rs", 'manifest.join("../../..")', 'manifest.join("../..")'),
    ("crates/rnav/src/front.rs", '"/../../../help"', '"/../../help"'),
    ("harness/front_diff.py", "ROOT = os.path.dirname(os.path.dirname(HERE))", "ROOT = os.path.dirname(HERE)"),
]


def git(*a):
    return subprocess.run(["git", *a], check=True, capture_output=True, text=True).stdout


def main():
    for src, dst in MOVES:
        if not os.path.exists(src):
            continue
        os.makedirs(os.path.dirname(dst) or ".", exist_ok=True)
        git("mv", src, dst)
    left = [f for f in git("ls-files", "rust").split("\n") if f]
    if left:
        sys.exit("relayout: still under rust/: " + ", ".join(left[:10]))
    n = 0
    for f in git("ls-files").split("\n"):
        if not f or SKIP.match(f) or not os.path.isfile(f):
            continue
        try:
            text = open(f, encoding="utf-8").read()
        except (UnicodeDecodeError, OSError):
            continue
        lines = text.splitlines(keepends=True)
        for k, ln in enumerate(lines):
            if "relayout:keep" in ln:
                continue
            for pat, rep in PATHS:
                ln = re.sub(pat, rep, ln)
            lines[k] = ln
        new = "".join(lines)
        if new != text:
            open(f, "w", encoding="utf-8", newline="").write(new)
            n += 1
    bad = []
    for f, old, new in CLIMBS:
        text = open(f, encoding="utf-8").read()
        if text.count(old) != 1:
            bad.append(f"{f}: {old!r} found {text.count(old)} times")
            continue
        open(f, "w", encoding="utf-8", newline="").write(text.replace(old, new))
    if bad:
        sys.exit("relayout: climb fixes that no longer fit:\n  " + "\n  ".join(bad))
    gi = ".gitignore"
    lines = open(gi).read().splitlines() if os.path.exists(gi) else []
    lines = [ln.replace("rust/target", "target") for ln in lines]
    if not any(ln.strip("/") == "target" for ln in lines):
        lines.append("/target/")
    open(gi, "w").write("\n".join(lines) + "\n")
    print(f"remove-go: 7. relayout: {len(MOVES)} moves, {n} files' paths rewritten, {len(CLIMBS)} climbs fixed")


if __name__ == "__main__":
    main()
