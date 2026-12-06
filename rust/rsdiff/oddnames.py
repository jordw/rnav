#!/usr/bin/env python3
"""oddnames.py <dir>: a tree of file and directory names that are not valid
UTF-8 (or, on Windows, not valid UTF-16), plus names in U+10FF00..U+10FFFF,
# go-only-begin
under <dir>/odd/, for the Go-vs-Rust harnesses (rust/SPIKE-step6-bytepaths.md).
# go-only-else
# under <dir>/odd/, for the harnesses (rust/SPIKE-step6-bytepaths.md).
# go-only-end

Every corpus generator (mkcorpus*.sh) calls it, and its lists query the
words below, so `files`, `orient`, `focus`, `refs`, the edits and the index
writer all meet such paths:

- needle text `zzodd`, Go/Python/Ruby symbols `ZzOdd` and `ZzOddCaller`;
- a name with the byte 0xFF, one with a lone continuation byte, one with a
  truncated sequence, a directory whose name is not UTF-8, and a nested
  `.gitignore` whose pattern holds the byte 0xFF;
- names holding U+10FF41 and U+10FFFF (valid UTF-8: the range rnav's
  lossless string encoding reserves; bstr.rs).

One spec serves every OS: a name is a Python str where '\\udcXX' is the raw
byte XX on Unix (the filesystem encoding's surrogateescape) and an unpaired
# go-only-begin
surrogate on Windows (what Go reads as WTF-8 there). macOS (APFS) refuses
names that are not UTF-8: those are skipped, and said so on stderr. File
contents are bytes: Go's bytes of the same names where a file mentions one.
# go-only-else
# surrogate on Windows (WTF-8 as rnav reads it there). macOS (APFS) refuses
# names that are not UTF-8: those are skipped, and said so on stderr. File
# contents are bytes: rnav's bytes of the same names where a file mentions one.
# go-only-end
"""
import os
import sys

BAD = "\udcff"  # 0xFF on Unix; U+DCFF (unpaired) on Windows
CONT = "\udc80"  # a lone continuation byte; U+DC80 on Windows
TRUNC = "\udcc3"  # the lead byte of a 2-byte sequence, alone; U+DCC3
HI = "\U0010ff41"  # valid UTF-8, inside bstr's reserved range
TOP = "\U0010ffff"

GO = b"package odd\n\n// ZzOdd: zzodd\nfunc ZzOdd() int {\n\tfor i := 0; i < 2; i++ {\n\t\tZzOddCaller() // zzodd in a loop\n\t}\n\treturn 1\n}\n\nfunc ZzOddCaller() {}\n"
PY = b"# zzodd\ndef ZzOdd():\n    for x in y:\n        ZzOddCaller(x)  # zzodd\n\ndef ZzOddCaller(x):\n    pass\n"
RB = b"# zzodd\nclass ZzOdd\n  def ZzOddCaller\n    zzodd\n  end\nend\n"
TXT = b"zzodd plain text\nanother zzodd line\n"

FILES = [
    ("odd/caf" + BAD + ".go", GO),
    ("odd/" + CONT + "lead.py", PY),
    ("odd/tail" + TRUNC, TXT),
    ("odd/d" + BAD + "ir/inner.go", GO.replace(b"package odd", b"package inner")),
    ("odd/d" + BAD + "ir/deeper/x.rb", RB),
    ("odd/hi" + HI + ".txt", TXT),
    ("odd/" + HI + "dir/" + TOP + ".py", PY),
    ("odd/mix" + HI + BAD + ".go", GO.replace(b"package odd", b"package mix")),
    ("odd/plain.go", GO.replace(b"package odd", b"package plain")),
    # go-only-begin
    # Ignored by odd/.gitignore's pattern `ign<0xFF>*` (Go's bytes of it).
    # go-only-else
    # # Ignored by odd/.gitignore's pattern `ign<0xFF>*` (rnav's bytes of it).
    # go-only-end
    ("odd/ign" + BAD + "x.txt", TXT),
    ("odd/ignplain.txt", TXT),
]

# The names above holding BAD, CONT or TRUNC, as exclude patterns (Windows).
WIN_EXCLUDE = ["/odd/caf*.go", "/odd/*lead.py", "/odd/tail*", "/odd/d*ir/", "/odd/mix*.go", "/odd/ign*x.txt"]


# go-only-begin
def go_bytes(s):
    """Go's string for the name `s` on this OS."""
# go-only-else
# def name_bytes(s):
#     """rnav's bytes for the name `s` on this OS."""
# go-only-end
    return s.encode("utf-8", "surrogatepass" if os.name == "nt" else "surrogateescape")


def main():
    root = sys.argv[1]
    made = skipped = 0
    os.makedirs(os.path.join(root, "odd"), exist_ok=True)
    with open(os.path.join(root, "odd", ".gitignore"), "wb") as f:
        # go-only-begin
        f.write(b"ign" + go_bytes(BAD) + b"*\n")
        # go-only-else
        # f.write(b"ign" + name_bytes(BAD) + b"*\n")
        # go-only-end
    for rel, body in FILES:
        p = os.path.join(root, *rel.split("/"))
        try:
            os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, "wb") as f:
                f.write(body)
            made += 1
        except (OSError, UnicodeError) as e:
            skipped += 1
            # go-only-begin
            print(f"oddnames: skipped {go_bytes(rel)!r}: {e.__class__.__name__}: {e}", file=sys.stderr)
            # go-only-else
            # print(f"oddnames: skipped {name_bytes(rel)!r}: {e.__class__.__name__}: {e}", file=sys.stderr)
            # go-only-end
    # Git for Windows may refuse to add a name with an unpaired surrogate;
    # rnav walks the tree, not git's index, and reads .gitignore files only,
    # so there those names stay untracked: excluded through .git/info/exclude
    # (wildcards: no spelling of the name itself needed).
    if os.name == "nt" and os.path.isdir(os.path.join(root, ".git")):
        os.makedirs(os.path.join(root, ".git", "info"), exist_ok=True)
        with open(os.path.join(root, ".git", "info", "exclude"), "a", encoding="utf-8", newline="\n") as f:
            f.write("".join(p + "\n" for p in WIN_EXCLUDE))
    print(f"oddnames: {made} files under {root}/odd" + (f", {skipped} skipped (this filesystem refuses the name)" if skipped else ""), file=sys.stderr)


if __name__ == "__main__":
    main()
