#!/usr/bin/env bash
# mkcorpus.sh <dir>: a small git repo full of the inputs `files` is most
# likely to disagree on (encodings, whitespace, tabwriter control bytes,
# ignore rules, excluded files). Used with rust/rsdiff/synthetic.txt.
set -euo pipefail
odd=$(cd "$(dirname "$0")" && pwd)/oddnames.py # non-UTF-8 and U+10FFxx names (macOS: skipped)
d=$1; rm -rf "$d"; mkdir -p "$d"; cd "$d"
git init -q .
cat > .gitignore <<'G'
*.log
!keep.log
build/
/rootonly.txt
docs/**/gen
[abc].tmp
# comment
  spaced.txt  
G
mkdir -p src/deep/er/est docs/a/gen docs/b build sub empty nested/inner
printf 'needle one\r\nneedle two\r\nno\r\n' > crlf.txt
printf 'x := needle\tcol2\tcol3\n\tneedle\t\tdouble\n' > tabs.go
printf 'needle\xc2\xa0\n\xe3\x80\x80needle lead ideographic\n\xc3\x89COLE needle\nstra\xc3\x9fe needle\n\xc4\xb0stanbul needle\nnEEdle mixed\n' > unicode.txt
printf 'caf\xe9 needle latin1\nescape \xff needle \xff closes\nlone \xff needle\n' > latin1.txt
printf 'ctl \x01 needle \x7f end\nsep \xe2\x80\xa8 needle\nvt \x0b needle \x0c ff\nquote " needle \\ back\n' > ctl.txt
printf 'needle\x00binary\n' > binary.bin
head -c 1100000 /dev/zero | tr '\0' 'a' > big.txt; echo ' needle' >> big.txt
ln -s crlf.txt link.txt
(cd sub && git init -q . && echo 'needle in nested repo' > n.txt && git add n.txt && git -c user.email=t@t -c user.name=t commit -qm sub)
echo 'needle in log' > x.log; echo 'needle kept' > keep.log
echo 'needle in build' > build/b.txt; echo 'needle rootonly' > rootonly.txt
echo 'needle in src rootonly' > src/rootonly.txt
echo 'needle gen' > docs/a/gen/g.txt; echo 'needle b' > docs/b/b.md
echo 'needle a.tmp' > a.tmp; echo 'needle d.tmp' > d.tmp
echo 'needle spaced' > spaced.txt
echo 'needle deep' > src/deep/er/est/deep.go
printf 'nested gitignore\n' > src/deep/.gitignore; echo 'ignored' > src/deep/.gitignore
echo 'needle ignored by nested' > src/deep/ignored; echo 'needle kept nested' > src/deep/kept
echo 'needle space name' > 'with space.txt'; echo 'needle bracket' > '[x].txt'; echo 'needle naive' > 'naïve.txt'
python3 - <<'P'
# Bytes, UTF-8, LF: the same corpus on every OS (Windows' text mode would
# write cp1252 and CRLF).
def put(name, text):
    open(name, "wb").write(text.encode("utf-8"))
lines = []
for i in range(1, 400):
    lines.append(("    " * (i % 4)) + f"line {i} " + ("needle " if i % 3 == 0 else "") + ("x" * (i % 50)))
put("many.txt", "\n".join(lines) + "\n")
put("long.txt", "a" * 70000 + " needle " + "b" * 10 + "\n")
open("cr_mid.txt", "wb").write(b"needle\rmid\r\r\nneedle end\r\r\r\n")
put("noeol.txt", "last needle")
put("wide.txt", "日本語 needle 中文\n" + "e\u0301 needle combining\n")
put("emptylines.txt", "\n\n\nneedle\n\n\n")
put("src/deep/er/main.go", "package main\n\nfunc main() {\n\tfor i := 0; i < 3; i++ {\n\t\tneedle(i)\n\t}\n}\n\nfunc needle(i int) {}\n")
put("src/app.rb", "class A\n  def go\n    items.each do |x|\n      needle(x)\n    end\n  end\nend\n")
put("src/app.py", "def f():\n    for x in y:\n        needle(x)\n    while True:\n        needle()\n")
put("src/app.ts", "export class C {\n  m() {\n    xs.forEach(x => needle(x));\n    xs.map(x =>\n      needle(x));\n  }\n}\n")
P
python3 "$odd" .
git add -A >/dev/null 2>&1 || true
git -c user.email=t@t -c user.name=t commit -qm init >/dev/null 2>&1 || true
