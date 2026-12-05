#!/usr/bin/env python3
"""Compare rnav's comment/string classifier with Python's own tokenizer.

Input: the JSON lines TestClassifyDump writes (one object per file, byte ranges
with class 1 = comment, 2 = string). For every file tokenize accepts:

  * every NAME token byte must be code (not inside a range);
  * every COMMENT, STRING and f-string text byte must be inside a range;
  * no range may be left open (an unterminated literal).

Mismatches are grouped by kind; the exit status is 1 when there are any.
Run it through classify-diff.sh, not directly.
"""
import json
import sys
import tokenize
from collections import Counter, defaultdict

FSTRING_TOKENS = {
    getattr(tokenize, n)
    for n in ("FSTRING_START", "FSTRING_MIDDLE", "FSTRING_END")
    if hasattr(tokenize, n)
}
NONCODE = {tokenize.COMMENT, tokenize.STRING} | FSTRING_TOKENS


def byte_classes(n, ranges):
    out = bytearray(n)
    for s, e, cls, _ in ranges:
        out[s:e] = bytes([cls]) * (e - s)
    return out


def tokens(path):
    """Yields (type, start_byte, end_byte, in_fstring) or raises on bad input."""
    with open(path, "rb") as f:
        raw = f.read()
    enc, _ = tokenize.detect_encoding(iter(raw.splitlines(keepends=True)).__next__)
    # Byte offset of each physical line, and its decoded text, as tokenize sees
    # them (it splits on \n; \r\n and lone \r stay in the line).
    starts, texts, off = [], [], 0
    for line in raw.split(b"\n"):
        starts.append(off)
        texts.append(line.decode(enc, errors="replace"))
        off += len(line) + 1

    def at(row, col):
        return starts[row - 1] + len(texts[row - 1][:col].encode(enc, errors="replace"))

    depth = 0
    out = []
    import io
    for tok in tokenize.tokenize(io.BytesIO(raw).readline):
        if tok.type == getattr(tokenize, "FSTRING_START", -1):
            depth += 1
        elif tok.type == getattr(tokenize, "FSTRING_END", -1):
            depth -= 1
        if tok.type in (tokenize.ENCODING, tokenize.ENDMARKER):
            continue
        out.append((tok.type, at(*tok.start), at(*tok.end), depth > 0, tok.string))
    return raw, out


def main():
    dump = sys.argv[1]
    per_kind = Counter()
    samples = defaultdict(list)
    files = skipped = bad_files = 0
    bad_paths = []
    with open(dump) as f:
        rows = [json.loads(l) for l in f if l.strip()]
    for row in rows:
        path = row["path"]
        try:
            raw, toks = tokens(path)
        except (SyntaxError, tokenize.TokenError, UnicodeDecodeError, IndentationError, LookupError):
            skipped += 1
            continue
        files += 1
        cls = byte_classes(len(raw), row["ranges"])
        found = False

        def miss(kind, start, text):
            nonlocal found
            found = True
            per_kind[kind] += 1
            if len(samples[kind]) < 8:
                line = raw.count(b"\n", 0, start) + 1
                samples[kind].append(f"{path}:{line}: {text[:70]!r}")

        for s, e, cl, _open in row["ranges"]:
            if _open:
                miss(f"open {'comment' if cl == 1 else 'string'}", s, raw[s:e].decode("utf-8", "replace"))
        for typ, s, e, in_f, text in toks:
            if typ == tokenize.NAME:
                if any(cls[s:e]):
                    kind = "name inside an f-string replacement field read as string" if in_f else "NAME not code"
                    miss(kind, s, text)
            elif typ in NONCODE:
                if s < e and not all(cls[s:e]):
                    miss(f"{tokenize.tok_name[typ]} byte read as code", s, text)
        bad_files += found
        if found:
            bad_paths.append(path)
    print(f"python: {files} files compared, {skipped} skipped (tokenize rejected them), {bad_files} with mismatches")
    for kind, n in per_kind.most_common():
        print(f"\n{n:6d}  {kind}")
        for s in samples[kind]:
            print(f"        {s}")
    if bad_paths:
        more = " (first 100)" if len(bad_paths) > 100 else ""
        print(f"\nfiles with mismatches{more}:")
        for p in bad_paths[:100]:
            print(f"        {p}")
    sys.exit(1 if per_kind else 0)


if __name__ == "__main__":
    main()
