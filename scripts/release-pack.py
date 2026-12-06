#!/usr/bin/env python3
"""release-pack.py <dir> <archive.tar.gz|archive.zip> <mtime epoch>

Packs <dir> as <basename(dir)>/... into a .tar.gz or .zip, deterministically:
entries sorted, one fixed mtime, owner 0/0, mode 0755 for the binary (rnav,
with or without .exe) and 0644 for everything else, gzip without a
name or timestamp. The same inputs give the same bytes on Linux, macOS and
Windows (scripts/release-build).
"""
import gzip, io, os, sys, tarfile, time, zipfile

src, arc, epoch = sys.argv[1], sys.argv[2], int(sys.argv[3])
top = os.path.basename(os.path.normpath(src))
EXEC = {"rnav", "rnav-go", "rnav.exe", "rnav-go.exe"}  # go-only
# go-only-begin
# go-only-else
# EXEC = {"rnav", "rnav.exe"}
# go-only-end
names = sorted(os.listdir(src))
for n in names:
    if not os.path.isfile(os.path.join(src, n)):
        sys.exit("release-pack: %s is not a regular file" % n)


def data(n):
    with open(os.path.join(src, n), "rb") as f:
        return f.read()


if arc.endswith(".tar.gz"):
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.PAX_FORMAT) as t:
        d = tarfile.TarInfo(top)
        d.type, d.mode, d.mtime = tarfile.DIRTYPE, 0o755, epoch
        t.addfile(d)
        for n in names:
            b = data(n)
            i = tarfile.TarInfo(top + "/" + n)
            i.size, i.mtime, i.mode = len(b), epoch, 0o755 if n in EXEC else 0o644
            i.uid = i.gid = 0
            i.uname = i.gname = ""
            t.addfile(i, io.BytesIO(b))
    with open(arc, "wb") as f:
        with gzip.GzipFile(filename="", mode="wb", fileobj=f, mtime=0, compresslevel=9) as g:
            g.write(buf.getvalue())
elif arc.endswith(".zip"):
    dt = time.gmtime(max(epoch, 315532800))[:6]  # zip cannot hold dates before 1980
    with zipfile.ZipFile(arc, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        d = zipfile.ZipInfo(top + "/", dt)
        d.external_attr = (0o40755 << 16) | 0x10
        d.create_system = 3
        z.writestr(d, b"")
        for n in names:
            i = zipfile.ZipInfo(top + "/" + n, dt)
            i.external_attr = (0o100755 if n in EXEC else 0o100644) << 16
            i.create_system = 3
            i.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(i, data(n))
else:
    sys.exit("release-pack: archive must end in .tar.gz or .zip: " + arc)
