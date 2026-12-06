#!/usr/bin/env python3
"""remove-go steps 3, 4 and 6 (scripts/remove-go): go-only markers, then the
replacement files. Run at the repo root.

Markers, in any tracked text file (any comment syntax: the marker is the
word, so `# go-only`, `// go-only`, `<!-- go-only -->` all work):
  <line> ... go-only            the line is deleted
  ... go-only-begin             a block: every line up to go-only-end is
  ...                           deleted (the marker lines too), except the
  ... go-only-else              lines after go-only-else, which are kept with
  # <kept line>                 their first comment marker ("# ", "// ", or
  ... go-only-end               a bare "#"/"//" on an empty line) removed

Replacement files: files/<path> replaces <path> (or creates it); each is
listed in files.manifest as `<path> <source> <sha256>` (source `-` for a new
file; source may differ from path when the file moves, and the source is
then deleted), and a source whose sha256 changed since is refused.
"""
import argparse, hashlib, os, re, subprocess, sys

D = os.path.dirname(os.path.abspath(__file__))
REL = os.path.relpath(D)
BEGIN, ELSE, END = "go-only-begin", "go-only-else", "go-only-end"
LINE = re.compile(r"\bgo-only\b(?!-)")


def uncomment(ln):
    m = re.match(r"^(\s*)(#|//)( ?)(.*)$", ln, re.S)
    if not m:
        raise ValueError(f"go-only-else line is not a comment: {ln!r}")
    return m.group(1) + m.group(4)


def markers():
    files = subprocess.run(["git", "ls-files", "-z"], capture_output=True, check=True).stdout.split(b"\0")
    changed = 0
    for f in files:
        f = f.decode()
        if not f or f.startswith(REL + "/") or f == "scripts/remove-go" or not os.path.isfile(f):
            continue
        try:
            text = open(f, encoding="utf-8").read()
        except (UnicodeDecodeError, OSError):
            continue
        if "go-only" not in text:
            continue
        out, state = [], None  # None | "go" | "else"
        for n, ln in enumerate(text.splitlines(keepends=True), 1):
            if BEGIN in ln:
                if state:
                    sys.exit(f"{f}:{n}: nested {BEGIN}")
                state = "go"
                continue
            if ELSE in ln:
                if state != "go":
                    sys.exit(f"{f}:{n}: {ELSE} outside a block")
                state = "else"
                continue
            if END in ln:
                if not state:
                    sys.exit(f"{f}:{n}: {END} without {BEGIN}")
                state = None
                continue
            if state == "go":
                continue
            if state == "else":
                out.append(uncomment(ln))
                continue
            if LINE.search(ln):
                continue
            out.append(ln)
        if state:
            sys.exit(f"{f}: unclosed {BEGIN}")
        new = "".join(out)
        if new != text:
            open(f, "w", encoding="utf-8", newline="").write(new)
            changed += 1
            print(f"remove-go: 3. go-only markers: {f}")
    return changed


def sha(p):
    return hashlib.sha256(open(p, "rb").read()).hexdigest()


def replacements(force):
    man = os.path.join(D, "files.manifest")
    if not os.path.exists(man):
        return 0
    bad, n = [], 0
    rows = [ln.split() for ln in open(man) if ln.strip() and not ln.startswith("#")]
    for path, src, want in rows:
        if src != "-" and (not os.path.exists(src) or sha(src) != want):
            bad.append(f"{src} changed since its replacement {path} was written")
    if bad:
        for b in bad:
            print("remove-go: 4. " + b)
        if not force:
            sys.exit("remove-go: 4. stale replacements: update scripts/remove-go.d/files (or --force)")
    for path, src, _ in rows:
        data = open(os.path.join(D, "files", path), "rb").read()
        if src not in ("-", path) and os.path.exists(src):
            subprocess.run(["git", "rm", "-q", "--", src], check=True)
        os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
        mode = os.stat(src).st_mode if src != "-" and os.path.exists(src) else None
        open(path, "wb").write(data)
        if mode is not None:
            os.chmod(path, mode)
        elif data.startswith(b"#!"):
            os.chmod(path, 0o755)
        n += 1
    print(f"remove-go: 4. {n} replacement files")
    return n


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--markers", action="store_true")
    ap.add_argument("--files", action="store_true")
    ap.add_argument("--force", action="store_true")
    a = ap.parse_args()
    if a.markers:
        print(f"remove-go: 3. {markers()} files had go-only markers")
    if a.files:
        replacements(a.force)
