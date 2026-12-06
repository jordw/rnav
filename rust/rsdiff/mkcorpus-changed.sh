#!/usr/bin/env bash
# mkcorpus-changed.sh <dir>: a git history of the inputs `rnav changed` is
# most likely to disagree on. Used with rust/rsdiff/changed-synthetic.txt
# (which mutates the work tree between commands and restores it).
#
# Commits (tags c1..c9, branch side, a merge, an empty commit):
# - c1, the root: Go/Python/TS/Rust/Java/Ruby/YAML/ERB sources, a binary, a
#   CRLF file, names with spaces, quotes and non-ASCII, a name that is not
#   UTF-8 (where the filesystem allows), an empty file
# - c2: body edits, a pure line shift, a nested method edit (the class is
#   not "modified"), a rename with an edit (R), a rename to another
#   extension (.txt -> .go), a delete, a binary edit, a mode-only change, a
#   file turned into a symlink (T, read as M), overloads, a YAML step edit
# - c3: a function moved between files (moved to/from), duplicate names in
#   one file (line-span addresses), Go receivers, a name that is not UTF-8
#   in source
# - c4: a 2,100-line body rewritten (lineDiff's raw-size fallback)
# - side + merge (c5): `changed <merge>` is against the first parent
# - c6: an empty commit; c7: a submodule added; c8: its pointer moved;
#   c9: a file deleted and a binary with NUL bytes added
# Siblings: <dir>-nogit (not a repo), <dir>-unborn (no commits),
# <dir>-subsrc (the submodule's source); in <dir>: shallow/ (a depth-2
# clone, ignored).
set -euo pipefail
odd=$(cd "$(dirname "$0")" && pwd)/oddnames.py # non-UTF-8 and U+10FFxx names (macOS: skipped)
d=$1
rm -rf "$d" "$d-nogit" "$d-unborn" "$d-subsrc"
mkdir -p "$d" "$d-nogit" "$d-unborn" "$d-subsrc"
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
n=0
commit() { n=$((n+1)); GIT_AUTHOR_DATE="2026-01-01T00:00:$(printf %02d $n)Z" GIT_COMMITTER_DATE="2026-01-01T00:00:$(printf %02d $n)Z" git commit -q --allow-empty "$@"; }

(cd "$d-unborn" && git init -q . && echo x > a.go)
echo 'package nogit' > "$d-nogit/x.go"
(cd "$d-subsrc" && git init -q . && printf 'package sub\n\nfunc S() {}\n' > s.go && git add -A && commit -m sub1 &&
  printf 'package sub\n\nfunc S() { _ = 1 }\n\nfunc T() {}\n' > s.go && git add -A && commit -m sub2)

cd "$d"
git init -q -b main . 2>/dev/null || { git init -q . && git checkout -q -b main; }
git config core.autocrlf false
printf 'shallow/\nignored/\n*.log\n' > .gitignore
mkdir -p go py ts rs java rb yml erb 'sp ace' bin

cat > go/server.go <<'E'
package server

type Server struct {
	Name string
}

func (s *Server) Start() error {
	return nil
}

func (s *Server) Stop() error {
	return nil
}

func Helper(a int) int {
	return a + 1
}

func Shifted() int {
	return 2
}

func Moved() string {
	return "moved"
}
E
cat > go/client.go <<'E'
package server

type Client struct{}

func (c *Client) Do() {}
E
cat > go/gone.go <<'E'
package server

func Gone() {}
E
cat > py/app.py <<'E'
class App:
    def run(self):
        return 1

    def stop(self):
        return 2


def main():
    App().run()
E
cat > ts/util.ts <<'E'
export class Box {
  open(): number {
    return 1;
  }
  close(): number {
    return 2;
  }
}

export function pad(s: string): string {
  return s;
}

export function pad2(s: string): string;
export function pad2(s: string, n: number): string;
export function pad2(s: string, n?: number): string {
  return s;
}
E
cat > rs/lib.rs <<'E'
pub struct Thing;

impl Thing {
    pub fn go(&self) -> i32 {
        1
    }
}

pub fn free() {}
E
cat > java/A.java <<'E'
public class A {
    void f(int x) {
        System.out.println(x);
    }
    void f(String s) {
        System.out.println(s);
    }
}
E
cat > rb/model.rb <<'E'
module Shop
  class Cart
    def total
      1
    end
  end
end
E
cat > yml/ci.yml <<'E'
jobs:
  build:
    steps:
      - name: Check out
        run: git checkout
      - name: Test it
        run: go test ./...
E
cat > erb/show.html.erb <<'E'
<% content_for :title do %>
  Hello
<% end %>
E
printf 'package crlf\r\n\r\nfunc Crlf() int {\r\n\treturn 1\r\n}\r\n' > go/crlf.go
printf 'package sp\n\nfunc Spaced() {}\n' > 'sp ace/x y.go'
printf 'package q\n\nfunc Quoted() {}\n' > "go/it's.go"
printf 'package u\n\nfunc Unicode() {}\n' > 'go/ü.go'
printf 'notes\n' > notes.txt
printf 'later go\n' > rename-me.txt
printf '\x00\x01\x02binary\x00' > bin/blob.bin
: > go/empty.go
printf '#!/bin/sh\necho hi\n' > tool.sh
printf 'package l\n\nfunc Linked() {}\n' > go/link.go
if printf 'package bad\n\nfunc Bad() {}\n' > "$(printf 'go/bad\377.go')" 2>/dev/null; then :; fi
python3 "$odd" .
git add -A && commit -m 'c1 root' && git tag c1

# c2
cat > go/server.go <<'E'
package server

// a comment line that shifts everything below

type Server struct {
	Name string
	Port int
}

func (s *Server) Start() error {
	s.Port = 1
	return nil
}

func (s *Server) Stop() error {
	return nil
}

func Helper(a int) int {
	return a + 2
}

func Shifted() int {
	return 2
}

func Moved() string {
	return "moved"
}

func Added() {}
E
cat > py/app.py <<'E'
class App:
    def run(self):
        return 10

    def stop(self):
        return 2


def main():
    App().run()
E
git mv go/client.go go/client2.go
printf 'package server\n\ntype Client struct{}\n\nfunc (c *Client) Do() {}\n\nfunc (c *Client) Undo() {}\n' > go/client2.go
git mv rename-me.txt go/renamed.go
printf 'package server\n\nfunc FromText() {}\n' > go/renamed.go
git rm -q go/gone.go
printf '\x00\x01\x03binary2\x00' > bin/blob.bin
chmod +x tool.sh
rm go/link.go && ln -s server.go go/link.go
sed -i.bak 's/return s;/return s + "";/' ts/util.ts && rm ts/util.ts.bak
sed -i.bak 's/go test .\/\.\.\./go test -race .\/.../' yml/ci.yml && rm yml/ci.yml.bak
python3 - <<'P' # c2 edits the odd names: a symbol added, one deleted, one renamed
import glob, os
for p in glob.glob('odd/caf*.go') + glob.glob('odd/d*ir/inner.go'):
    s = open(p, 'rb').read()
    open(p, 'wb').write(s.replace(b'func ZzOddCaller() {}', b'func ZzOddCaller() { _ = 2 }\n\nfunc ZzOddNew() {}'))
for p in glob.glob('odd/*lead.py'):
    os.remove(p)
for p in glob.glob('odd/hi*.txt'):
    os.rename(p, p.replace('hi', 'moved', 1))
P
printf 'public class A {\n    void f(int x) {\n        System.out.println(x + 1);\n    }\n    void f(String s) {\n        System.out.println(s);\n    }\n    void f() {}\n}\n' > java/A.java
git add -A && commit -m 'c2 edits, renames, delete, binary, mode, symlink' && git tag c2

# c3: move Moved() to client2.go, duplicate names, a non-UTF-8 name in source
python3 - <<'E'
import re
p = "go/server.go"
s = open(p, encoding="utf-8", newline="").read()
s = s.replace('func Moved() string {\n\treturn "moved"\n}\n\n', "")
open(p, "w", encoding="utf-8", newline="").write(s)
p = "go/client2.go"
s = open(p, encoding="utf-8", newline="").read()
s += '\nfunc Moved() string {\n\treturn "moved"\n}\n'
open(p, "w", encoding="utf-8", newline="").write(s)
open("py/dup.py", "w", newline="").write("class X:\n    def same(self):\n        return 1\n\n\nclass Y:\n    def same(self):\n        return 2\n")
open("go/weird.go", "wb").write(b"package w\n\nfunc W\xffx() {}\n\nfunc Norm() {}\n")
E
printf 'module Shop\n  class Cart\n    def total\n      2\n    end\n\n    def count\n      0\n    end\n  end\nend\n' > rb/model.rb
git add -A && commit -m 'c3 move, duplicates' && git tag c3

# c4: a 2,100-line body rewritten
python3 - <<'E'
lines = ["package big", "", "func Big() {"] + ["\t_ = %d" % i for i in range(2100)] + ["}", ""]
open("go/big.go", "w", newline="").write("\n".join(lines))
E
git add -A && commit -m 'c4 big' && git tag c4pre
python3 - <<'E'
lines = ["package big", "", "func Big() {"] + ["\t_ = %d + 1" % i for i in range(2100)] + ["}", ""]
open("go/big.go", "w", newline="").write("\n".join(lines))
E
git add -A && commit -m 'c4 big rewrite' && git tag c4

# side branch and merge
git checkout -q -b side c3
printf 'package server\n\nfunc Side() {}\n' > go/side.go
git add -A && commit -m 'side work'
git checkout -q main
GIT_AUTHOR_DATE=2026-01-01T00:01:00Z GIT_COMMITTER_DATE=2026-01-01T00:01:00Z git merge -q --no-ff -m 'c5 merge side' side && git tag c5

commit -m 'c6 empty' && git tag c6

# A git that refuses a local submodule still gets c7/c8 (as empty commits).
if git -c protocol.file.allow=always submodule --quiet add "$d-subsrc" mods/sub 2>/dev/null; then
  (cd mods/sub && git checkout -q HEAD~1)
  # A relative url: the commit ids do not depend on where the corpus is.
  git config -f .gitmodules submodule.mods/sub.url "../$(basename "$d")-subsrc"
fi
git add -A && commit -m 'c7 submodule' && git tag c7
if [ -e mods/sub/.git ]; then (cd mods/sub && git checkout -q main 2>/dev/null || git checkout -q master); fi
git add -A && commit -m 'c8 submodule moved' && git tag c8

git rm -q go/crlf.go
printf '\x00NUL\x00' > bin/nul.dat
printf 'package crlf\r\n\r\nfunc Crlf2() int {\r\n\treturn 1\r\n}\r\n' > go/crlf2.go
git add -A && commit -m 'c9 delete, binary add' && git tag c9
git tag v1 c4

git clone -q --depth 2 "file://$PWD" shallow 2>/dev/null
echo "corpus: $d ($(git rev-list --count HEAD) commits)"
