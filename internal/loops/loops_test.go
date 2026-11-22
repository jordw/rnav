package loops

import (
	"strings"
	"testing"
	"time"
)

// at finds the (innermost) loop containing the first occurrence of needle on
// the line that holds it, using needle's column — the way refs/files query.
func at(t *testing.T, path, src, needle string) (*Loop, int) {
	t.Helper()
	in := Analyze(path, []byte(src))
	for i, l := range strings.Split(src, "\n") {
		if c := strings.Index(l, needle); c >= 0 {
			return in.At(i+1, []int{c + 1})
		}
	}
	t.Fatalf("needle %q not in source", needle)
	return nil, 0
}

func expectLoop(t *testing.T, path, src, needle, kind string, line, depth int) {
	t.Helper()
	l, d := at(t, path, src, needle)
	if kind == "" {
		if l != nil {
			t.Errorf("%s: %q tagged in loop %s L%d, want none", path, needle, l.Kind, l.Line)
		}
		return
	}
	if l == nil {
		t.Errorf("%s: %q not in a loop, want %s L%d", path, needle, kind, line)
		return
	}
	if l.Kind != kind || l.Line != line || d != depth {
		t.Errorf("%s: %q in %s L%d depth %d, want %s L%d depth %d", path, needle, l.Kind, l.Line, d, kind, line, depth)
	}
}

const rubySrc = `class PhotosController < ApplicationController
  def index
    @photos = Photo.where(album: params[:album])  # "each do" in a comment
    msg = "don't @photos.each do |p| here"
    ActiveRecord::Base.transaction do
      audit_log.save!
    end
    respond_to do |format|
      format.html { render :index }
    end
    @photos.each do |photo|
      photo.comments.count
      photo.tags.map { |t| t.owner.name }
      if photo.featured?
        Feature.where(photo: photo)
      end
    end
    Photo.where(x: 1).find_each(batch_size: 50) do |p|
      p.touch_later
    end
    names = @photos.map(&:owner_name)
    sql = <<~SQL
      SELECT * FROM photos -- each do |x|
    SQL
    after_heredoc_call
    5.times { |i| ping(i) }
    loop do
      break if poll_once
    end
    while queue.any?
      queue.pop.process
    end
    retry_count += 1 while flaky?
    for x in list do
      handle(x)
    end
    validates :name, if: :persisted?
    link = link_to "x", y, class: "btn"
    not_a_loop_call
  end

  def total = @photos.sum(&:size)

  def later
    stuff.each_with_index do |s, i|
      s.helper(i)
    end
  end
end
`

func TestRubyLoops(t *testing.T) {
	cases := []struct {
		needle string
		kind   string
		line   int
		depth  int
	}{
		{"Photo.where(album", "", 0, 0},
		{"audit_log", "", 0, 0},            // transaction do: runs once
		{"render :index", "", 0, 0},        // respond_to / format.html blocks
		{"@photos.each", "", 0, 0},         // the receiver is evaluated once
		{"photo.comments", ".each", 11, 1}, // the N+1 line
		{"t.owner", ".map", 13, 2},         // nested brace block
		{"photo.tags", ".each", 11, 1},     // receiver of the inner block
		{"Feature.where", ".each", 11, 1},  // inside an if inside the loop
		{"p.touch_later", "", 0, 0},        // find_each is a library method, not core Ruby
		{"owner_name", ".map", 21, 1},      // symbol-to-proc block-pass
		{"SELECT", "", 0, 0},               // heredoc body
		{"after_heredoc_call", "", 0, 0},   // heredoc didn't confuse nesting
		{"ping", ".times", 26, 1},
		{"poll_once", "loop", 27, 1},
		{"queue.pop", "while", 30, 1},
		{"retry_count", "", 0, 0}, // modifier while opens no block
		{"handle(x)", "for", 34, 1},
		{"not_a_loop_call", "", 0, 0}, // everything above closed correctly
		{"s.helper", ".each_with_index", 45, 1},
	}
	for _, c := range cases {
		expectLoop(t, "app/controllers/photos_controller.rb", rubySrc, c.needle, c.kind, c.line, c.depth)
	}
	// The endless def must not swallow the following `end`s: `later` is still
	// a method at class level, so its loop closes before the class does.
	in := Analyze("x.rb", []byte(rubySrc))
	for _, l := range in.Loops {
		if l.Kind == ".each_with_index" && l.EndLine != 47 {
			t.Errorf("each_with_index ends L%d, want 47", l.EndLine)
		}
	}
}

const erbSrc = `<h1>Photos</h1>
<p>We each do our part</p>
<%# @photos.each do |p| — a comment tag %>
<% @photos.each do |photo| %>
  <div class="photo">
    <%= photo.title %>
    <% photo.comments.each do |c| -%>
      <%= c.author.name %>
    <% end -%>
  </div>
<% end %>
<%= link_to "All", photos_path, class: "btn" %>
<%= form_with(model: @photo) do |f| %>
  <%= f.text_field :title %>
<% end %>
<%= render partial: "photo", collection: @photos %>
<%= render @comments %>
<%= render @photo %>
<%= render "shared/footer" %>
<%= @photos.map { |p| p.slug }.join(", ") %>
`

func TestERBLoops(t *testing.T) {
	path := "app/views/photos/index.html.erb"
	expectLoop(t, path, erbSrc, "each do our part", "", 0, 0)
	expectLoop(t, path, erbSrc, "photo.title", ".each", 4, 1)
	expectLoop(t, path, erbSrc, "c.author", ".each", 7, 2)
	expectLoop(t, path, erbSrc, "link_to", "", 0, 0)
	expectLoop(t, path, erbSrc, "f.text_field", "", 0, 0) // form_with block
	expectLoop(t, path, erbSrc, "p.slug", ".map", 20, 1)
	// A collection render iterates inside the framework, not in the source:
	// no lexical loop to report.
	expectLoop(t, path, erbSrc, "@comments", "", 0, 0)
}

func TestBraceLoops(t *testing.T) {
	js := `function f(xs) {
  const a = "for (x of y) {";
  xs.forEach((x) => {
    db.query(x);
  });
  for (const y of xs) {
    load(y);
  }
  // while (true) {
  once();
  const ys = xs.map(x => x.id);
  if (ok) { single(); }
}
`
	expectLoop(t, "a.js", js, "db.query", ".forEach", 3, 1)
	expectLoop(t, "a.js", js, "load(y)", "for", 6, 1)
	expectLoop(t, "a.js", js, "once()", "", 0, 0)
	expectLoop(t, "a.js", js, "x.id", ".map", 11, 1)
	expectLoop(t, "a.js", js, "single()", "", 0, 0)

	goSrc := `package p
func g(xs []int) {
	for _, x := range xs {
		use(x)
	}
	after()
	for i := len(xs) - 1; i >= 0; i-- {
		back(i)
	}
	for {
		spin()
	}
}
`
	expectLoop(t, "a.go", goSrc, "use(x)", "for", 3, 1)
	expectLoop(t, "a.go", goSrc, "after()", "", 0, 0)
	expectLoop(t, "a.go", goSrc, "back(i)", "for", 7, 1)
	expectLoop(t, "a.go", goSrc, "spin()", "for", 10, 1)

	c := `void f(int n) {
    for (int i = 0; i < n; i++) g(i);
    if (n) { h(); }
    do { k(); } while (n--);
    tail();
}
`
	expectLoop(t, "a.c", c, "h()", "", 0, 0) // brace-less for body doesn't leak
	expectLoop(t, "a.c", c, "k()", "do", 4, 1)
	expectLoop(t, "a.c", c, "tail()", "", 0, 0)

	rs := `fn h<'a>(xs: &'a [i32]) {
    xs.iter().for_each(|x| work(x));
    let c = 'c';
    while go() {
        step();
    }
    done();
}
`
	expectLoop(t, "a.rs", rs, "work(x)", ".for_each", 2, 1)
	expectLoop(t, "a.rs", rs, "step()", "while", 4, 1)
	expectLoop(t, "a.rs", rs, "done()", "", 0, 0)
}

// A `/` that would start a regex but has no closing `/` on its line — a JSX
// closing tag — is an operator: the regex scan mustn't swallow later braces.
func TestBraceLoops_JSXClosingTagIsNotRegex(t *testing.T) {
	jsx := `function List({ items, n }) {
  const head = <div>
    title
  </div>;
  for (const x of items) {
    push(x);
  }
  const ok = /a\/b[/]c/g.test(s);
  while (ok) {
    spin();
  }
  const half = n / 2;
  return (
    <ul>
      {items.map((it) => (
        <li>{it.name}</li>
      ))}
    </ul>
  );
}
function after() {
  tail();
}
`
	for _, path := range []string{"a.jsx", "a.tsx"} {
		expectLoop(t, path, jsx, "push(x)", "for", 5, 1)
		expectLoop(t, path, jsx, "spin()", "while", 9, 1)
		expectLoop(t, path, jsx, "half", "", 0, 0)
		expectLoop(t, path, jsx, "it.name", ".map", 15, 1)
		expectLoop(t, path, jsx, "tail()", "", 0, 0)
	}
	// The class `[/]` and the escape `\/` don't end the regex: its `{` stays inert.
	re := "const r = /[/{]\\/{/;\nfor (;;) {\n  step();\n}\nend();\n"
	expectLoop(t, "a.js", re, "step()", "for", 2, 1)
	expectLoop(t, "a.js", re, "end()", "", 0, 0)

	// A Swift extended regex `#/ … /#` may span lines; its `}` stays inert.
	sw := "for x in xs {\n  let r = #/\n    [}]\n  /#\n  f(x)\n}\ng()\n"
	expectLoop(t, "a.swift", sw, "f(x)", "for", 1, 1)
	expectLoop(t, "a.swift", sw, "g()", "", 0, 0)
	if l, _ := at(t, "a.swift", sw, "f(x)"); l != nil && l.EndLine != 6 {
		t.Errorf("a.swift: for ends L%d, want L6", l.EndLine)
	}
}

// A `</` is a JSX closing tag even when another `/` follows on its line: read
// as a regex it would eat a comment's start, or a `.map(` between two tags.
func TestBraceLoops_JSXClosingTagBeforeSlash(t *testing.T) {
	// The reviewer's repro: `/p> /` as a regex left `{` of the comment as code.
	repro := "for (;;) {\n  y = <p>\n  </p> // {\n}\nafter()\n"
	expectLoop(t, "a.jsx", repro, "y = ", "for", 1, 1)
	expectLoop(t, "a.jsx", repro, "after()", "", 0, 0)
	if l, _ := at(t, "a.jsx", repro, "y = "); l != nil && l.EndLine != 4 {
		t.Errorf("a.jsx: for ends L%d, want L4", l.EndLine)
	}

	two := "const a = <p><b>x</b> <i>y</i></p>;\nfor (;;) {\n  step();\n}\nafter()\n"
	expectLoop(t, "a.jsx", two, "step()", "for", 2, 1)
	expectLoop(t, "a.jsx", two, "after()", "", 0, 0)

	// `/b> {xs.map((x) => <i>{x}</` as a regex hid the .map call.
	mp := "const a = <p><b>n</b> {xs.map((x) => <i>{x}</i>)}</p>;\nafter()\n"
	expectLoop(t, "a.tsx", mp, "{x}", ".map", 1, 1)
	expectLoop(t, "a.tsx", mp, "after()", "", 0, 0)
}

// An apostrophe inside a word in JSX text isn't a char literal: paired with a
// later quote it hid a `{`, and the unmatched `}` then closed the loop early.
func TestBraceLoops_JSXTextApostrophe(t *testing.T) {
	jsx := "for (;;) {\n  y = <p>Don't {a ? 'x' : 'y'}</p>;\n  z = <p>it's\n  {b} it's</p>;\n  step();\n}\nafter()\n"
	expectLoop(t, "a.jsx", jsx, "step()", "for", 1, 1)
	expectLoop(t, "a.jsx", jsx, "after()", "", 0, 0)

	// Char literals that follow a letter still close: Rust b'{', C++ L'}'
	// and u8'x', and lifetimes after `&`/`<` are untouched.
	rs := "fn f<'a>(s: &'a [u8]) {\n  for c in s {\n    if *c == b'{' || *c == b'}' { g(); }\n    h(c);\n  }\n  done();\n}\n"
	expectLoop(t, "a.rs", rs, "h(c)", "for", 2, 1)
	expectLoop(t, "a.rs", rs, "g()", "for", 2, 1)
	expectLoop(t, "a.rs", rs, "done()", "", 0, 0)
	cc := "for (;;) {\n  if (c == L'}' || c == u8'x') { g(); }\n  h(1'000);\n}\ndone();\n"
	expectLoop(t, "a.cpp", cc, "h(1", "for", 1, 1)
	expectLoop(t, "a.cpp", cc, "done()", "", 0, 0)
}

// A lone `"` in JSX text is text, not a string to the next `"` across lines.
func TestBraceLoops_JSXTextDoubleQuote(t *testing.T) {
	for _, text := range []string{`a "quote`, `5" {x}`, `5" {xs.map((x) => (`} {
		jsx := "for (;;) {\n  y = <p>" + text + "</p>;\n  step();\n}\nafter()\n"
		if strings.HasSuffix(text, "(") {
			jsx = "for (;;) {\n  y = <p>" + text + "\n    <i>{x}</i>\n  ))}</p>;\n  step();\n}\nafter()\n"
		}
		for _, path := range []string{"a.jsx", "a.tsx", "a.js"} {
			expectLoop(t, path, jsx, "step()", "for", 1, 1)
			expectLoop(t, path, jsx, "after()", "", 0, 0)
		}
	}
	// JS strings end at an unescaped newline; `return'x'` (minified) opens
	// one, and a backslash-newline continues it, so the `{` stays inside.
	js := "for (;;) {\n  if (a) return'{'\n  s = \"a\\\n  {\";\n  step();\n}\nafter()\n"
	expectLoop(t, "a.js", js, "step()", "for", 1, 1)
	expectLoop(t, "a.js", js, "after()", "", 0, 0)

	// Rust and PHP strings still span lines, braces inside them inert.
	rs := "fn f() {\n  for x in xs {\n    let s = \"a {\n    b\";\n    g(x);\n  }\n  done();\n}\n"
	expectLoop(t, "a.rs", rs, "g(x)", "for", 2, 1)
	expectLoop(t, "a.rs", rs, "done()", "", 0, 0)
	php := "<?php\nforeach ($xs as $x) {\n  $s = \"a }\n  b\";\n  g($x);\n}\ndone();\n"
	expectLoop(t, "a.php", php, "g($x)", "foreach", 2, 1)
	expectLoop(t, "a.php", php, "done()", "", 0, 0)
}

// JSX text is stepped over as text: a quote in it never opens a string,
// wherever it stands, while `{…}` inside it is code with its loops.
func TestBraceLoops_JSXTextContext(t *testing.T) {
	for _, text := range []string{"{u.name}'s", "José's", "'Quoted", "do's", `say "x`} {
		jsx := "for (const u of us) {\n  y = <p>" + text + " {u.xs.map(x => (\n    <i>{x}</i>\n  ))}</p>;\n  step();\n}\nafter()\n"
		for _, path := range []string{"a.jsx", "a.tsx"} {
			expectLoop(t, path, jsx, "<i>{x}", ".map", 2, 2)
			expectLoop(t, path, jsx, "step()", "for", 1, 1)
			expectLoop(t, path, jsx, "after()", "", 0, 0)
			if l, _ := at(t, path, jsx, "step()"); l != nil && l.EndLine != 6 {
				t.Errorf("%s %q: for ends L%d, want L6", path, text, l.EndLine)
			}
		}
	}

	// Attribute strings are raw and may span lines; `{…}` in a tag is code;
	// `return`, `?` and `:` put JSX in operand position.
	attr := "function f(xs) {\n  if (a) return <a title=\"{ x\n  }\" k={xs.map(x => x)}>t/x</a>;\n" +
		"  const v = a ? <b>it's</b> : <>{xs.forEach(g)}</>;\n  for (;;) {\n    step();\n  }\n}\nafter()\n"
	expectLoop(t, "a.jsx", attr, "x => x", ".map", 3, 1)
	expectLoop(t, "a.jsx", attr, "(g)", ".forEach", 4, 1)
	expectLoop(t, "a.jsx", attr, "step()", "for", 5, 1)
	expectLoop(t, "a.jsx", attr, "after()", "", 0, 0)

	// TSX generic arrows aren't elements; in .ts `<T>x` is a type assertion.
	gen := "const f = <T,>(x: T) => {\n  for (;;) {\n    g();\n  }\n};\nconst v = <Foo>bar;\nafter()\n"
	for _, path := range []string{"a.tsx", "a.ts"} {
		expectLoop(t, path, gen, "g()", "for", 2, 1)
		expectLoop(t, path, gen, "after()", "", 0, 0)
	}

	// An element that never closes falls back to the plain scan from its `<`.
	for _, src := range []string{
		"for (;;) {\n  y = <p>it's\n  g();\n}\nafter()\n",
		"x = <div>{a}\nfor (;;) {\n  g();\n}\nafter()\n",
		"x = <div>{a\nfor (;;) {\n  g();\n}\nafter()\n",
	} {
		expectLoop(t, "a.jsx", src, "g()", "for", nthLine(src, "for"), 1)
		expectLoop(t, "a.jsx", src, "after()", "", 0, 0)
	}
}

func nthLine(src, needle string) int {
	return strings.Count(src[:strings.Index(src, needle)], "\n") + 1
}

// Minified ESM: a string right after import/from/export/default is a string.
func TestBraceLoops_JSMinifiedStrings(t *testing.T) {
	for _, src := range []string{
		`import{a}from"https://esm.sh/x";for(;;){g()}`,
		"import{a}from\"./x/\";for(;;){g()}\nfor (const x of xs) {\n  h(x);\n}\n",
		`import"./polyfill/";for(;;){g()}`,
		`export*from"./a/";for(;;){g()}`,
		`export default"{";for(;;){g()}`,
	} {
		for _, path := range []string{"a.js", "a.mjs", "a.ts"} {
			expectLoop(t, path, src, "g()", "for", 1, 1)
			if strings.Contains(src, "h(x)") {
				expectLoop(t, path, src, "h(x)", "for", 2, 1)
			}
		}
	}
	// A quote that doesn't close on its line is stray: only it is skipped.
	stray := "a = b ' c; for (;;) { g(); } after();\n"
	for _, path := range []string{"a.js", "a.ts"} {
		expectLoop(t, path, stray, "g()", "for", 1, 1)
		expectLoop(t, path, stray, "after()", "", 0, 0)
	}
	// A keyword after `.` is a property: `stats.in / 2` divides.
	prop := "const a = stats.in / 2; if (a) { for (;;) { g(); } } const b = a / 2; after();\n"
	for _, path := range []string{"a.js", "a.ts"} {
		expectLoop(t, path, prop, "g()", "for", 1, 1)
		expectLoop(t, path, prop, "after()", "", 0, 0)
	}
}

// A `<` that only looks like it opens an element in operand position — after
// `<<` or a postfix ++/--, or a TS type parameter list — isn't JSX.
func TestBraceLoops_JSXFalseTags(t *testing.T) {
	body := "export function C({us}) {\n  for (const u of us) {\n    out.push(<p>{u.name}'s {u.xs.map(x => (\n" +
		"      <i>{x}</i>\n    ))}</p>);\n    step();\n  }\n  after();\n}\n"
	for _, head := range []string{
		"type F = <T = string>(x: T) => T;",
		"type F = <const T,>(x: T) => T;",
		"type F = <const T>(x: T) => T;",
		"type F = <T extends X = Y>(x: T) => T;",
		"type F = <in T>(x: T) => void;",
		"type F = <out T>() => T;",
		"const mask = 1<<bits;",
		"const m = x<<k;",
		"for (let i = 0; i++<n;) {}",
		"while (n--<lim) {}",
	} {
		src := head + "\n" + body
		for _, path := range []string{"a.tsx", "a.jsx"} {
			if strings.HasPrefix(head, "type") && path == "a.jsx" {
				continue
			}
			expectLoop(t, path, src, "<i>{x}", ".map", 4, 2)
			expectLoop(t, path, src, "step()", "for", 3, 1)
			expectLoop(t, path, src, "after()", "", 0, 0)
			if l, _ := at(t, path, src, "step()"); l != nil && l.EndLine != 8 {
				t.Errorf("%s %q: for ends L%d, want L8", path, head, l.EndLine)
			}
		}
	}

	// A false entry that closes mustn't swallow the code between.
	js := "const m = 1<<i;\nconst f = x => \"<b>\" + x;\nfor (const y of ys) {\n  g(y);\n}\n" +
		"const h = \"</b></b>\";\nfor (;;) {\n  step();\n}\n"
	expectLoop(t, "a.js", js, "g(y)", "for", 3, 1)
	expectLoop(t, "a.js", js, "step()", "for", 7, 1)

	// An unclosed element at the top spends the rescan budget: the rest of
	// the file gets the plain scan, quotes included, not worse than that.
	src := "const v = a ? <b>{x}</b : 0;\n" + body
	expectLoop(t, "a.jsx", src, "<i>{x}", ".map", 4, 2)
	expectLoop(t, "a.jsx", src, "step()", "for", 3, 1)
	expectLoop(t, "a.jsx", src, "after()", "", 0, 0)
}

// Elements after open frames don't copy the frame stack: N of each stays fast.
func TestBraceLoops_JSXLinear(t *testing.T) {
	n := 80000
	src := strings.Repeat("(", n) + strings.Repeat("<a/>,", n)
	start := time.Now()
	Analyze("a.jsx", []byte(src))
	if d := time.Since(start); d > time.Second {
		t.Errorf("a.jsx: %d open frames and elements took %v", n, d)
	}

	// A run of escaped quotes with no close: each is stray, none rescans
	// the line. A real string on the next line still closes.
	for _, q := range []string{`\"`, `\'`} {
		src := "x=" + strings.Repeat(q, n) + "\ns = \"{\" + '{'; for (;;) { g(); }\nafter();\n"
		start := time.Now()
		Analyze("a.js", []byte(src))
		if d := time.Since(start); d > time.Second {
			t.Errorf("a.js: %d of %s took %v", n, q, d)
		}
		expectLoop(t, "a.js", src, "g()", "for", 2, 1)
		expectLoop(t, "a.js", src, "after()", "", 0, 0)
	}
}

func TestPythonLoops(t *testing.T) {
	py := `def f(xs):
    """
    for x in docstring:
        not_a_loop()
    """
    for x in xs:
        fetch(x)

        again(x)
    after()
    while ok(): step()
`
	expectLoop(t, "a.py", py, "not_a_loop", "", 0, 0)
	expectLoop(t, "a.py", py, "fetch(x)", "for", 6, 1)
	expectLoop(t, "a.py", py, "again(x)", "for", 6, 1)
	expectLoop(t, "a.py", py, "after()", "", 0, 0)
	expectLoop(t, "a.py", py, "step()", "while", 11, 1)
}
