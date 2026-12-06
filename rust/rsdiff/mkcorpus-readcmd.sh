#!/usr/bin/env bash
# mkcorpus-readcmd.sh <dir> [--big]: a small git repo of the inputs `orient`
# and `focus` are most likely to disagree on. Used with
# rust/rsdiff/readcmd-synthetic.txt (and, with --big, readcmd-dirty.txt).
#
# - every language rnav parses, with containers, members and receivers
# - CRLF, no trailing newline, empty files, non-UTF-8 bytes in source and in
#   names, the Kelvin sign and long s (case folding), the 100-line outline floor
# - a 1.2 MiB source file (outside the index: the walk skips > 1 MiB) and a
#   300-line function (file:N past the 120-line enclosing limit)
# - YAML and ERB (file-scoped addresses: steps[label], content_for:x)
# - same-named symbols in several files and case variants (ambiguity
#   ballots, preferExactCase), overload declarations without bodies
# - ignored and untracked files, a nested repo, a symlink, a directory named
#   like a source file, names with spaces, colons and brackets
# --big adds 27 files of 1 MiB of noise so the index passes 32 MiB: from then
#   on a tick defers a few edited files to the dirty tracker instead of
#   rewriting the index, and readers must re-parse those (symbolsWithDirty).
set -euo pipefail
odd=$(cd "$(dirname "$0")" && pwd)/oddnames.py # non-UTF-8 and U+10FFxx names (macOS: skipped)
d=$1; big=${2:-}
rm -rf "$d"; mkdir -p "$d"
# A file outside any repo, by absolute path (readcmd-synthetic.txt; fixed
# contents, unlike a system file such as /etc/hostname).
printf 'outside any repo\nsecond line\n' > "$d.outside.txt"
cd "$d"
git init -q .
printf 'ignored/\n*.gen.go\n' > .gitignore
mkdir -p go/sub py ts js rs java kt scala lua zig cs swift php cpp c rb yml ignored sub dir.go 'sp ace'

cat > go/server.go <<'E'
package server

// Server serves.
type Server struct {
	Name string
	Port int
	inner
}

type Handler interface {
	Serve(x int) error
}

func (s *Server) Close() error { return nil }

func (s *Server) Start(port int, opts ...string) (err error) {
	s.Port = port
	if port == 0 {
		return nil
	}
	return nil
}

func NewServer(name string) *Server {
	return &Server{Name: name}
}

func helper() {}

const Version = "1.0"

var Default = NewServer("x")
E
cat > go/client.go <<'E'
package server

type Client struct{ s *Server }

func (c *Client) Close() error { return nil }

func NewServer2() {}

func FileHash() {}

func fileHash() {}

func Start() {}
E
printf 'package server\r\n\r\n// CRLF file.\r\nfunc Crlf(a int) int {\r\n\treturn a\r\n}\r\n\r\ntype CrT struct {\r\n\tA int\r\n}\r\n\r\nfunc (c CrT) M() {}\r\n' > go/crlf.go
printf 'package server\n\nfunc NoNewline() {\n}' > go/nonl.go
: > go/empty.go
printf 'package server\n\n// caf\xe9 \xff\nfunc Latin(s string) string { return "\xe9\xff" }\n\nfunc \xe9t\xe9() {}\n\nfunc K\xe2\x84\xaaelvin() {}\n\nfunc \xc5\xbfort() {}\n' > go/latin1.go
python3 - <<'P'
# UTF-8 and LF on every OS (Windows' text mode: the code page and CRLF).
import random
r = random.Random(7)
# 100 and 101 lines: the outline floor.
for n, name in [(100, "go/hundred.go"), (101, "go/hundred1.go")]:
    body = ["package server", ""]
    i = 0
    while len(body) < n - 3:
        body += [f"func F{i}() {{", f"\t_ = {i}", "}"]
        i += 1
    while len(body) < n:
        body.append("// pad")
    open(name, "w", encoding="utf-8", newline="").write("\n".join(body[:n]) + "\n")
# A 300-line function and a long file (outline).
lines = ["package server", "", "func Long() {"] + [f"\t_ = {i}" for i in range(300)] + ["}", ""]
for i in range(150):
    lines += [f"func G{i}(a, b int) (int, error) {{ return a + b, nil }}"]
lines += ["type Wide struct {"] + [f"\tF{i} int" for i in range(40)] + ["}"]
open("go/long.go", "w", encoding="utf-8", newline="").write("\n".join(lines) + "\n")
# 1.2 MiB of Go: outside the index (the walk skips files over 1 MiB).
with open("go/huge.go", "w", encoding="utf-8", newline="") as f:
    f.write("package server\n\nfunc HugeFirst() {\n")
    while f.tell() < 1_250_000:
        f.write(f"\t_ = \"{r.random()}\"\n")
    f.write("}\n\nfunc HugeLast() {}\n")
# A minified one-line JS file.
open("js/min.js", "w", encoding="utf-8", newline="").write("function a(){return 1}" + "".join(f"function m{i}(x){{return x+{i}}}" for i in range(3000)) + "\n")
P
cp go/server.go ignored/server.go
cp go/client.go go/x.gen.go
printf 'package server\n\nfunc Untracked() {}\n' > go/untracked.go
printf 'package sub\n\nfunc Close() {}\n\ntype Server struct{}\n' > go/sub/sub.go
ln -s server.go go/link.go
echo 'not a dir' > dir.go/inner.txt
printf 'package server\n\nfunc Spaced() {}\n' > 'sp ace/s p.go'
# Windows has no ':' in names (Git Bash maps it to U+F03A, or the write fails).
printf 'package server\n\nfunc Coloned() {}\n' > 'go/a:b.go' || true
printf 'package server\n\nfunc Bracketed() {}\n' > 'go/[x].go'

cat > py/models.py <<'E'
import os


@dataclass
@other(x=1)
class Model(Base):
    """Doc."""

    def save(self, force: bool = False) -> None:
        pass

    async def load(self):
        return 1

    @property
    def name(self):
        return "n"


def helper(a, b):
    return a + b


class Model2:
    def save(self):
        pass
E
cat > ts/app.ts <<'E'
export interface Props {
  name: string;
}

export class App {
  private x = "{";
  render(props: Props): string {
    return `${props.name}{`;
  }
  static create(): App { return new App(); }
}

export function main(argv: string[] = ["{"]): number {
  return 0;
}

export const arrow = (a: number) => a + 1;

export type Alias = { a: number };

function overload(a: string): void;
function overload(a: number): void;
function overload(a: any): void {}
E
cat > js/util.js <<'E'
class Util {
  constructor() { this.a = 1; }
  run() { return 2; }
}
function helper(x) { return x; }
module.exports = { Util, helper };
E
cat > rs/lib.rs <<'E'
pub struct Server {
    name: String,
}

impl Server {
    pub fn new(name: &str) -> Self {
        Server { name: name.into() }
    }
    pub fn close(&self) {}
}

pub trait Close {
    fn close(&self);
}

pub enum Kind { A, B }

pub fn helper<'a>(s: &'a str) -> &'a str where 'a: 'a { s }

macro_rules! m { () => {} }
E
cat > java/Server.java <<'E'
package x;

public class Server {
    private int port;

    public Server(int port) {
        this.port = port;
    }

    public void close() {}

    interface Inner {
        void run();
    }

    enum Mode { A, B }
}
E
cat > kt/Server.kt <<'E'
package x

class Server(val port: Int) {
    fun close() {}
    companion object {
        fun create(): Server = Server(1)
    }
}

object Registry {
    fun register(s: Server) {}
}

fun helper(a: Int): Int = a

data class Point(val x: Int, val y: Int)
E
cat > scala/Server.scala <<'E'
package x

class Server(port: Int) {
  def close(): Unit = {}
  def start(p: Int): Int = p
}

object Server {
  def apply(p: Int): Server = new Server(p)
}

trait Closer {
  def close(): Unit
}

case class Point(x: Int, y: Int)
E
cat > lua/mod.lua <<'E'
local M = {}

function M.start(port)
  return port
end

function M:close()
end

local function helper(a)
  return a
end

return M
E
cat > zig/main.zig <<'E'
const std = @import("std");

pub const Server = struct {
    port: u16,

    pub fn init(port: u16) Server {
        return .{ .port = port };
    }

    pub fn close(self: *Server) void {
        _ = self;
    }
};

pub fn helper(a: i32) i32 {
    return a;
}

test "helper" {
    _ = helper(1);
}
E
cat > cs/Server.cs <<'E'
namespace X
{
    public class Server
    {
        public int Port { get; set; }

        public Server(int port) { Port = port; }

        public void Close() { }

        public static Server Create() => new Server(1);
    }

    public interface IClose { void Close(); }

    public enum Mode { A, B }

    public record Point(int X, int Y);
}
E
cat > swift/Server.swift <<'E'
import Foundation

class Server {
    var port: Int

    init(port: Int) {
        self.port = port
    }

    func close() {}
}

extension Server {
    func start() -> Bool { return true }
}

protocol Closer {
    func close()
}

struct Point { var x: Int }

func helper(_ a: Int) -> Int { return a }
E
cat > php/Server.php <<'E'
<?php
namespace X;

class Server {
    private $port;

    public function __construct($port) {
        $this->port = $port;
    }

    public function close() {}

    public static function create() { return new Server(1); }
}

interface Closer { public function close(); }

trait Helper { public function help() {} }

function helper($a) { return $a; }
E
cat > cpp/server.cpp <<'E'
#include <string>

namespace net {

class Server {
public:
    Server(int port);
    void close();
    int port() const { return port_; }
private:
    int port_;
};

Server::Server(int port) : port_(port) {}

void Server::close() {}

void overload(int);
void overload(double);
void overload(int a) {}

template <typename T>
T helper(T a) { return a; }

struct Point { int x; int y; };

}  // namespace net
E
cat > c/server.c <<'E'
#include <stdio.h>

struct server {
    int port;
    /* a comment { */
    char *name; // trailing
};

typedef struct server server_t;

static int helper(int a) {
    return a;
}

int server_start(struct server *s, const char *fmt) {
    if (s == NULL) {
        return -1;
    }
    return 0;
}

#define MAX(a, b) ((a) > (b) ? (a) : (b))
E
cp c/server.c c/server.h
cat > rb/server.rb <<'E'
module Net
  class Server
    attr_reader :port

    def initialize(port)
      @port = port
    end

    def close
    end

    def self.create
      new(1)
    end
  end

  def helper(a)
    a
  end
end
E
cat > rb/show.html.erb <<'E'
<% content_for :sidebar do %>
  <p>side</p>
<% end %>
<%= render partial: "x" %>
<% content_for :title, "T" %>
<div>
  <% @items.each do |i| %>
    <%= i %>
  <% end %>
</div>
E
cat > yml/deploy.yml <<'E'
name: deploy
on:
  push:
    branches: [main]
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Verify rollout
        run: echo ok
      - name: "Quoted 'step'"
        run: echo q
  deploy:
    needs: build
    steps:
      - name: Verify rollout
        run: echo again
E
cat > yml/config.yaml <<'E'
version: 1
server:
  port: 80
  name: x
E
printf 'Some notes.\nLine two.\n' > NOTES.md
printf 'all:\n\techo hi\n' > Makefile
(cd sub && git init -q . && printf 'package sub\n\nfunc NestedOnly() {}\n' > n.go && git add n.go && git -c user.email=t@t -c user.name=t commit -qm sub)
if [ "$big" = --big ]; then
  mkdir -p noise
  python3 - <<'P'
import random
r = random.Random(11)
table = bytes(10 if x < 4 else 33 + x % 130 for x in range(256))
for i in range(27):
    with open(f"noise/n{i:02}.txt", "wb") as f:
        f.write(r.randbytes(1_040_000).translate(table))
P
fi
python3 "$odd" .
git add -A . 2>/dev/null
git reset -q go/untracked.go
git -c user.email=t@t -c user.name=t commit -qm init
