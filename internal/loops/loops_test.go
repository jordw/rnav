package loops

import (
	"strings"
	"testing"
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
