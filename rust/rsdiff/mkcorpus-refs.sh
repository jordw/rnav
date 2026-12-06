#!/usr/bin/env bash
# mkcorpus-refs.sh <dir>: a small git repo of the inputs `refs` is most likely
# to disagree on. Used with rust/rsdiff/refs-synthetic.txt (which also edits
# it). The name `Widget` appears in code, comments and strings of every
# language the classifier knows (and some it guesses), so each file's
# classification shows in the counts line.
#
# - every classifier language, with defs, calls, refs, loops (in-loop tags)
#   and the classifier's hard cases (heredocs, raw strings, f-strings,
#   templates, regex literals, Lua long brackets, =begin, YAML quotes)
# - Ruby DSL `declared` symbols (has_many :photos -> role decl)
# - test and view files: _test.go, test_x.py, x.spec.ts, test/, spec/,
#   __tests__/, .erb, .vue; a file named Rakefile
# - CRLF, tabs inside a line (tabwriter), non-UTF-8 bytes and U+2028 in a
#   line (JSON), <>& (no HTML escaping), the name followed by blanks and '('
# - a binary file and an unreadable file holding the name, a symlink to one,
#   an ignored file, a nested repo, a 1.2 MiB file (not walked), names with
#   spaces and colons, a JS template nested 100k deep (stack depth)
set -euo pipefail
odd=$(cd "$(dirname "$0")" && pwd)/oddnames.py # non-UTF-8 and U+10FFxx names (macOS: skipped)
d=$1
rm -rf "$d"; mkdir -p "$d"; cd "$d"
git init -q .
printf 'ignored/\n' > .gitignore
mkdir -p go py ts js rs java kt scala lua zig cs swift php cpp c rb yml sh misc test spec web/__tests__ app/views ignored 'sp ace' nested

cat > go/widget.go <<'E'
package widget

// Widget is a widget. Widget again.
type Widget struct{ N int }

func NewWidget() *Widget { return &Widget{} }

func (w *Widget) Run() string {
	s := "Widget in a string"
	r := `raw Widget`
	for i := 0; i < 3; i++ {
		_ = Widget{N: i}
		w.Run ()
	}
	return s + r + string('W')
}

func Use() { x := NewWidget(); x.Run(); _ = Widget /* Widget */ {} }
E
printf 'package widget\n\nimport "testing"\n\nfunc TestWidget(t *testing.T) { _ = Widget{} }\n' > go/widget_test.go
cat > py/widget.py <<'E'
class Widget:
    """Widget docs."""
    def run(self):
        for x in range(3):
            Widget()
        return f"{Widget!r} and {Widget:>{width}} Widget" + 'Widget' + r'Widget'

# Widget comment
def make(): return Widget ()
s = '''Widget
Widget'''
E
printf 'from widget import Widget\n\ndef test_it():\n    assert Widget()\n' > py/test_widget.py
cat > ts/widget.ts <<'E'
export class Widget { run() { return `Widget ${new Widget()} ${`Widget ${Widget}`}`; } }
// Widget
const re = /Widget"/g; const d = a / Widget / 2;
for (const w of [Widget]) { w.forEach(() => Widget); }
[1, 2].map(x => new Widget());
const s = "Widget" + 'Widget';
E
printf 'import { Widget } from "./widget";\ndescribe("x", () => { it("y", () => new Widget()); });\n' > ts/widget.spec.ts
printf 'export const t = () => <div>don'"'"'t Widget</div>;\nfunction Widget() { return 1; }\n' > ts/view.tsx
printf 'test("Widget", () => Widget());\n' > web/__tests__/w.js
printf 'module.exports = function Widget() {}; // Widget\n' > js/widget.js
cat > rs/widget.rs <<'E'
/// Widget
pub struct Widget;
impl Widget { pub fn run(&self) -> &'static str { r#"Widget "# } }
fn f<'a>(w: &'a Widget) -> char { for _ in 0..3 { Widget::run(w); } 'W' }
/* Widget /* nested Widget */ Widget */
fn g() { let _ = b"Widget"; let _ = Widget; }
E
printf 'class Widget {\n  String s = """\n    Widget\n    """;\n  void run() { for (int i=0;i<3;i++) { new Widget(); } }\n}\n' > java/Widget.java
printf 'class Widget { fun run() = "Widget ${Widget()}" }\n/* Widget /* x */ Widget */\nfun f() { listOf(1).forEach { Widget() } }\n' > kt/Widget.kt
printf "object Widget { val s = \"\"\"Widget\"\"\"; def f = 'sym; val c = 'W' }\n// Widget\nclass Use { Widget.f }\n" > scala/Widget.scala
printf -- '-- Widget\nlocal Widget = {}\nlocal s = [[Widget]]\n--[==[ Widget ]==]\nfunction Widget.run() for i=1,3 do Widget.run() end end\n' > lua/widget.lua
printf 'const Widget = struct {};\nconst s = \\\\Widget line\n;\nconst t = @"Widget";\n// Widget\npub fn run() void { while (true) { _ = Widget{}; } }\n' > zig/widget.zig
printf 'class Widget {\n  string a = @"Widget ""x""";\n  string b = $"{Widget.X} Widget";\n  string c = """\n  Widget\n  """;\n  void Run() { foreach (var x in xs) { Widget.Run(); } }\n}\n' > cs/Widget.cs
printf 'struct Widget { let s = #"Widget "#; let t = """\nWidget\n"""; }\n// Widget\nfunc f() { for _ in 0..<3 { _ = Widget() } }\n' > swift/Widget.swift
printf '<?php\nclass Widget {}\n$a = <<<EOT\nWidget $x\nEOT;\n# Widget\n#[Attr] function f() { foreach ($xs as $x) { new Widget(); } }\n$b = "Widget";\n' > php/widget.php
printf 'struct Widget {};\nauto s = R"x(Widget)x";\nint n = 1'"'"'000; // Widget\nvoid f() { for (;;) { Widget w; } }\n' > cpp/widget.cpp
printf '#include "Widget.h"\nstruct Widget { int n; };\n/* Widget */\nchar c = '"'"'W'"'"';\nvoid Widget_run(struct Widget *w) { while (1) { w->n++; } }\n' > c/widget.c
cat > rb/widget.rb <<'E'
class Widget < ApplicationRecord
  has_many :photos
  belongs_to :owner
  # Widget
  def run
    photos.each do |p|
      Widget.new(p)
    end
    s = <<~TXT
      Widget in heredoc
    TXT
    "Widget #{Widget.name}"
  end
end
=begin
Widget
=end
E
printf 'class Photo\n  def photos; Widget.photos; end\nend\n' > rb/photo.rb
printf 'describe Widget do\n  it { Widget.new }\nend\n' > spec/widget_spec.rb
printf 'task :Widget do\n  sh "Widget"\nend\n' > Rakefile
printf '<%% @widgets.each do |w| %%>\n  <%%= Widget.label(w) %%>\n<%% end %%>\n' > app/views/index.html.erb
printf '<template><Widget/></template>\n<script>export default { Widget }</script>\n' > app/views/w.vue
printf 'jobs:\n  Widget: "Widget"\n  x: don'"'"'t Widget # Widget\n  y: '"'"'Widget'"'"'\n' > yml/ci.yaml
printf '#!/bin/sh\n# Widget\necho "Widget" '"'"'Widget'"'"' ${#Widget} $#\ncat <<EOF\nWidget\nEOF\nWidget() { :; }\nfor i in 1 2; do Widget; done\n' > sh/widget.sh
printf 'Widget\tWidget\t\ttabs\n' > misc/tabs.txt
printf 'Widget\r\nWidget (\r\nfoo Widget\r\n' > misc/crlf.go
printf 'x Widget \xff\xfe bytes\nWidget \xe2\x80\xa8 sep <a>&</a>\n' > misc/bytes.txt
printf 'notes: Widget, "Widget", // Widget\n' > misc/notes.md
printf 'Widget\0binary Widget\n' > misc/binary.dat
printf 'Widget locked\n' > misc/locked.txt
printf 'Widget ignored\n' > ignored/w.go
printf 'Widget spaced\n' > 'sp ace/a b.go'
printf 'Widget colon\n' > 'misc/c:d.txt' 2>/dev/null || true # not on Windows
ln -s ../go/widget.go misc/link.go 2>/dev/null || true
(cd nested && git init -q . && printf 'Widget nested\n' > n.go)
python3 - <<'P'
big = b"// Widget big\n" + b"x" * (1200 * 1024) + b"\n"
open("misc/big.go", "wb").write(big)
deep = b"const Widget = 1;\nconst t = `" + b"${`" * 100000 + b"\n"
open("js/deep.js", "wb").write(deep)
P
python3 "$odd" .
git add -A -- . ':!nested'
git -c user.email=a@b -c user.name=n commit -qm init
chmod 000 misc/locked.txt
