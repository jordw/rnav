#!/usr/bin/env python3
"""fixtures.py: the fixture corpora Go code generated, frozen.

# go-only-begin
internal/codeindex/ondemand/cmd/fixturecorpus (Go) writes every string
literal of some Go test files, plus deterministic mutants, as NNNNNN<ext>
for each of a list of extensions, the same bytes under every extension.
Go and those test files go away, so the corpus is kept here as a tarball:
# go-only-else
# Before the cutover a Go generator wrote every string literal of the Go
# implementation's test files, plus deterministic mutants, as NNNNNN<ext> for
# each of a list of extensions, the same bytes under every extension. Its
# output is kept here as a tarball:
# go-only-end
each input once, named NNNNNN (no extension), plus a member EXTS listing the
extensions. USTAR, members sorted, mtime 0, uid/gid 0, no owner names, mode
0644, xz preset 9: the same corpus gives the same bytes.

# go-only-begin
    fixtures.py freeze <dir> <tarball>   # dir: fixturecorpus output (+ extra exts)
# go-only-else
    # fixtures.py freeze <dir> <tarball>   # dir: NNNNNN<ext> files
# go-only-end
    fixtures.py expand <tarball> <dir>   # NNNNNN<ext> for every ext (hard links)

freeze leaves an existing tarball alone when its content is the same, and
refuses a dir whose extensions disagree on an input's bytes.
"""
import io
import lzma
import os
import sys
import tarfile


def freeze(src, tarball):
    inputs, exts = {}, set()
    for name in sorted(os.listdir(src)):
        stem, ext = os.path.splitext(name)
        if not (len(stem) == 6 and stem.isdigit()):
            sys.exit(f"fixtures: unexpected file {name!r} in {src}")
        exts.add(ext)
        with open(os.path.join(src, name), "rb") as f:
            data = f.read()
        if stem in inputs and inputs[stem] != data:
            sys.exit(f"fixtures: {stem} differs between extensions in {src}")
        inputs[stem] = data
    exts = sorted(exts)
    for stem in inputs:
        for e in exts:
            if not os.path.exists(os.path.join(src, stem + e)):
                sys.exit(f"fixtures: {stem}{e} missing in {src}")
    members = [("EXTS", ("\n".join(exts) + "\n").encode())] + sorted(inputs.items())
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.USTAR_FORMAT) as tf:
        for name, data in members:
            ti = tarfile.TarInfo(name)
            ti.size, ti.mtime, ti.mode, ti.uid, ti.gid, ti.uname, ti.gname = len(data), 0, 0o644, 0, 0, "", ""
            tf.addfile(ti, io.BytesIO(data))
    raw = buf.getvalue()
    if os.path.exists(tarball):
        with open(tarball, "rb") as f:
            if lzma.decompress(f.read()) == raw:
                print(f"fixtures: {tarball} unchanged ({len(inputs)} inputs x {len(exts)} exts)")
                return 0
    os.makedirs(os.path.dirname(os.path.abspath(tarball)), exist_ok=True)
    with open(tarball, "wb") as f:
        f.write(lzma.compress(raw, format=lzma.FORMAT_XZ, check=lzma.CHECK_CRC64, preset=9))
    print(f"fixtures: wrote {tarball} ({len(inputs)} inputs x {len(exts)} exts)")
    return 0


def expand(tarball, dest):
    os.makedirs(dest, exist_ok=True)
    with open(tarball, "rb") as f:
        tf = tarfile.open(fileobj=io.BytesIO(lzma.decompress(f.read())), mode="r")
    exts = None
    n = 0
    for ti in tf:
        data = tf.extractfile(ti).read()
        if ti.name == "EXTS":
            exts = data.decode().split()
            continue
        first = os.path.join(dest, ti.name + exts[0])
        with open(first, "wb") as f:
            f.write(data)
        for e in exts[1:]:
            p = os.path.join(dest, ti.name + e)
            try:
                os.link(first, p)
            except OSError:
                with open(p, "wb") as f:
                    f.write(data)
        n += 1
    print(f"fixtures: {n} inputs x {len(exts)} exts in {dest}")
    return 0


def main(argv):
    if len(argv) == 3 and argv[0] == "freeze":
        return freeze(argv[1], argv[2])
    if len(argv) == 3 and argv[0] == "expand":
        return expand(argv[1], argv[2])
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
