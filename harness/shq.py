"""shq.quote: shlex.quote for the command lists (scripts/rsdiff evals each
line in bash), extended to strings holding surrogate escapes (Python's
os.fsdecode of a name that is not UTF-8): those become $'...' words with
\\xHH for every byte that is not printable ASCII, so the list stays UTF-8
and bash hands rnav the original bytes (docs/port/SPIKE-step6-bytepaths.md)."""
import shlex


def quote(s):
    try:
        s.encode("utf-8")
        return shlex.quote(s)
    except UnicodeEncodeError:
        pass
    out = []
    for b in s.encode("utf-8", "surrogateescape"):
        c = chr(b)
        if 0x20 <= b < 0x7F and c not in "'\\":
            out.append(c)
        else:
            out.append("\\x%02x" % b)
    return "$'" + "".join(out) + "'"
