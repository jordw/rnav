#!/usr/bin/env python3
"""Seeds bugs into the Rust structedit port one at a time and checks that
set_diff.py catches each (rust/SPIKE-step4-set.md). Restores the source
after every mutant.

# go-only-begin
  set_mutants.py --go-dump <setdump> --seeds <seeds.bin> --corpus DIR... [--scratch DIR]
# go-only-else
#   set_mutants.py [--scratch DIR] [--only TEXT]
#
# set_diff.py runs in check mode: the mutated rnav against the golden.
# go-only-end
"""
import argparse, os, subprocess, sys

SRC = "rust/crates/rnav/src/structedit.rs"
MUTANTS = [
    ("plainSafe allows a trailing ':'", '&& !s.ends_with(b":")', ""),
    ("yamlUnit defaults to 4", "    if unit == 0 {\n        2\n", "    if unit == 0 {\n        4\n"),
    ("flow delete of the last item keeps the comma",
     "res(parent.entries[idx - 1].val.end, e.val.end, Vec::new(), \"delete\")",
     "res(e.start, e.val.end, Vec::new(), \"delete\")"),
    ("surrogate pairs decode to U+FFFD", "if (0xD800..0xDC00).contains(&rr) &&", "if false &&"),
    ("item labels match case-sensitively", "a.to_ascii_lowercase() == *b", "*a == *b"),
    ("looksTyped forgets 0o", '|| t.starts_with(b"0o")', ""),
    ("capList caps at 19", "const MAX: usize = 20;", "const MAX: usize = 19;"),
    ("block scalars swallow trailing blank lines", "                    if ln.start + ln.indent == ln.end {\n                        l += 1;\n                        continue;\n                    }\n", ""),
    ("jsonUnit ignores tabs", "let t = trim_left_of(l, b\" \\t\");\n        if !t.is_empty() && t.len() < l.len()", "let t = trim_left_of(l, b\" \");\n        if !t.is_empty() && t.len() < l.len()"),
    ("excerpt cuts at 41", "if s.len() > 40 {", "if s.len() > 41 {"),
    ("anchors are not kept on a block rewrite", "let start = if v.pre > 0 { v.pre } else { e.sep };", "let start = e.sep;"),
    ("JSON insert ignores the document's separator", "self.src[last.key_end..last.val.start].to_vec()", "b\": \".to_vec()"),
    ("flow plain scalars end at any '#'", "if c == b'#' && self.pos > start && is_sp(src[self.pos - 1]) {", "if c == b'#' {"),
    ("json.Valid accepts a trailing comma", "            if top == b'{' {\n                if i >= s.len() || s[i] != b'\"' {", "            if i < s.len() && (s[i] == b']' || s[i] == b'}') { continue; }\n            if top == b'{' {\n                if i >= s.len() || s[i] != b'\"' {"),
]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--go-dump", required=True)  # go-only
    ap.add_argument("--seeds", required=True)  # go-only
    ap.add_argument("--corpus", nargs="*", default=[])  # go-only
    ap.add_argument("--scratch", default="/tmp/setmut")
    ap.add_argument("--only", help="run the mutants whose name contains this")
    a = ap.parse_args()
    orig = open(SRC).read()
    caught = 0
    try:
        for name, old, new in MUTANTS:
            if a.only and a.only not in name:
                continue
            if orig.count(old) != 1:
                print(f"SKIP {name}: pattern matches {orig.count(old)} times")
                continue
            open(SRC, "w").write(orig.replace(old, new))
            b = subprocess.run(["cargo", "build", "--release", "-p", "rnav", "-q"], cwd="rust", capture_output=True, text=True)
            if b.returncode != 0:
                print(f"SKIP {name}: does not build\n{b.stderr[-500:]}")
                continue
            # go-only-begin
            r = subprocess.run([sys.executable, "rust/rsdiff/set_diff.py", "--go-dump", a.go_dump, "--rust",
                                "rust/target/release/rnav", "--seeds", a.seeds, "--corpus", *a.corpus, "-n", "300",
                                "--synth", "600", "--ops", "8", "--scratch", a.scratch, "--show", "0"],
                               capture_output=True, text=True)
            line = (r.stdout.strip().split("\n") or [""])[0]
            # go-only-else
            # r = subprocess.run([sys.executable, "rust/rsdiff/set_diff.py", "--rust", "rust/target/release/rnav",
            #                     "--scratch", a.scratch, "--show", "0"], capture_output=True, text=True,
            #                    env=dict(os.environ, RS_GOLDEN="check"))
            # line = (r.stdout.strip().split("\n") or [""])[-1]
            # go-only-end
            ok = r.returncode != 0
            caught += ok
            print(f"{'CAUGHT' if ok else 'MISSED'} {name}: {line}")
    finally:
        open(SRC, "w").write(orig)
        subprocess.run(["cargo", "build", "--release", "-p", "rnav", "-q"], cwd="rust")
    print(f"{caught}/{len([m for m in MUTANTS if not a.only or a.only in m[0]])} mutants caught")
    total = len([m for m in MUTANTS if not a.only or a.only in m[0]])
    return 0 if caught == total else 1


if __name__ == "__main__":
    sys.exit(main())
