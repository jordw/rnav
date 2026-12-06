//! Ports of internal/loops/loops_test.go and crlf_test.go (rust/GO-TESTS-index-E.md).
//! corpus_test.go (TestCorpusBalance) is dropped: it only prints, reads its
//! corpus from LOOPS_CORPUS and uses Go scanner counters.
use super::*;
use std::time::{Duration, Instant};

/// loops.Analyze(path, src).Loops: no loops for a language `lang` doesn't know.
fn analyze_path(path: &str, src: &[u8]) -> Vec<Loop> {
    lang(path.as_bytes()).map(|l| analyze(l, src)).unwrap_or_default()
}

/// `at`: the innermost loop containing the first occurrence of needle on the
/// line that holds it, using needle's column, the way refs/files query.
fn at_needle(path: &str, src: &str, needle: &str) -> (Option<Loop>, i64) {
    let loops = analyze_path(path, src.as_bytes());
    for (i, l) in src.split('\n').enumerate() {
        if let Some(c) = l.find(needle) {
            return match at(&loops, i as i64 + 1, &[c as i64 + 1]) {
                Some((l, d)) => (Some(l.clone()), d),
                None => (None, 0),
            };
        }
    }
    panic!("needle {needle:?} not in source");
}

#[track_caller]
fn expect_loop(path: &str, src: &str, needle: &str, kind: &str, line: i64, depth: i64) {
    let (l, d) = at_needle(path, src, needle);
    if kind.is_empty() {
        if let Some(l) = l {
            panic!("{path}: {needle:?} tagged in loop {} L{}, want none", l.kind, l.line);
        }
        return;
    }
    let Some(l) = l else { panic!("{path}: {needle:?} not in a loop, want {kind} L{line}") };
    assert!(
        l.kind == kind && l.line == line && d == depth,
        "{path}: {needle:?} in {} L{} depth {d}, want {kind} L{line} depth {depth}",
        l.kind,
        l.line
    );
}

fn end_line(path: &str, src: &str, needle: &str) -> Option<i64> {
    at_needle(path, src, needle).0.map(|l| l.end_line)
}

/// Go's time limit in release builds; debug builds get 10 s.
fn limit(go: Duration) -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_secs(10)
    } else {
        go
    }
}

const RUBY_SRC: &str = r#"class PhotosController < ApplicationController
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
"#;

/// TestRubyLoops.
#[test]
fn ruby_loops() {
    for (needle, kind, line, depth) in [
        ("Photo.where(album", "", 0, 0),
        ("audit_log", "", 0, 0),            // transaction do: runs once
        ("render :index", "", 0, 0),        // respond_to / format.html blocks
        ("@photos.each", "", 0, 0),         // the receiver is evaluated once
        ("photo.comments", ".each", 11, 1), // the N+1 line
        ("t.owner", ".map", 13, 2),         // nested brace block
        ("photo.tags", ".each", 11, 1),     // receiver of the inner block
        ("Feature.where", ".each", 11, 1),  // inside an if inside the loop
        ("p.touch_later", "", 0, 0),        // find_each is a library method
        ("owner_name", ".map", 21, 1),      // symbol-to-proc block-pass
        ("SELECT", "", 0, 0),               // heredoc body
        ("after_heredoc_call", "", 0, 0),   // heredoc didn't confuse nesting
        ("ping", ".times", 26, 1),
        ("poll_once", "loop", 27, 1),
        ("queue.pop", "while", 30, 1),
        ("retry_count", "", 0, 0), // modifier while opens no block
        ("handle(x)", "for", 34, 1),
        ("not_a_loop_call", "", 0, 0), // everything above closed correctly
        ("s.helper", ".each_with_index", 45, 1),
    ] {
        expect_loop("app/controllers/photos_controller.rb", RUBY_SRC, needle, kind, line, depth);
    }
    // The endless def must not swallow the following `end`s.
    for l in analyze_path("x.rb", RUBY_SRC.as_bytes()) {
        if l.kind == ".each_with_index" {
            assert_eq!(l.end_line, 47, "each_with_index end line");
        }
    }
}

const ERB_SRC: &str = r#"<h1>Photos</h1>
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
"#;

/// TestERBLoops.
#[test]
fn erb_loops() {
    let p = "app/views/photos/index.html.erb";
    expect_loop(p, ERB_SRC, "each do our part", "", 0, 0);
    expect_loop(p, ERB_SRC, "photo.title", ".each", 4, 1);
    expect_loop(p, ERB_SRC, "c.author", ".each", 7, 2);
    expect_loop(p, ERB_SRC, "link_to", "", 0, 0);
    expect_loop(p, ERB_SRC, "f.text_field", "", 0, 0); // form_with block
    expect_loop(p, ERB_SRC, "p.slug", ".map", 20, 1);
    // A collection render iterates inside the framework: no lexical loop.
    expect_loop(p, ERB_SRC, "@comments", "", 0, 0);
}

/// TestBraceLoops.
#[test]
fn brace_loops() {
    let js = r#"function f(xs) {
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
"#;
    expect_loop("a.js", js, "db.query", ".forEach", 3, 1);
    expect_loop("a.js", js, "load(y)", "for", 6, 1);
    expect_loop("a.js", js, "once()", "", 0, 0);
    expect_loop("a.js", js, "x.id", ".map", 11, 1);
    expect_loop("a.js", js, "single()", "", 0, 0);

    let go_src = "package p\nfunc g(xs []int) {\n\tfor _, x := range xs {\n\t\tuse(x)\n\t}\n\tafter()\n\tfor i := len(xs) - 1; i >= 0; i-- {\n\t\tback(i)\n\t}\n\tfor {\n\t\tspin()\n\t}\n}\n";
    expect_loop("a.go", go_src, "use(x)", "for", 3, 1);
    expect_loop("a.go", go_src, "after()", "", 0, 0);
    expect_loop("a.go", go_src, "back(i)", "for", 7, 1);
    expect_loop("a.go", go_src, "spin()", "for", 10, 1);

    let c = "void f(int n) {\n    for (int i = 0; i < n; i++) g(i);\n    if (n) { h(); }\n    do { k(); } while (n--);\n    tail();\n}\n";
    expect_loop("a.c", c, "h()", "", 0, 0); // brace-less for body doesn't leak
    expect_loop("a.c", c, "k()", "do", 4, 1);
    expect_loop("a.c", c, "tail()", "", 0, 0);

    let rs = "fn h<'a>(xs: &'a [i32]) {\n    xs.iter().for_each(|x| work(x));\n    let c = 'c';\n    while go() {\n        step();\n    }\n    done();\n}\n";
    expect_loop("a.rs", rs, "work(x)", ".for_each", 2, 1);
    expect_loop("a.rs", rs, "step()", "while", 4, 1);
    expect_loop("a.rs", rs, "done()", "", 0, 0);
}

/// TestBraceLoops_JSXClosingTagIsNotRegex.
#[test]
fn brace_loops_jsx_closing_tag_is_not_regex() {
    let jsx = r#"function List({ items, n }) {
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
"#;
    for path in ["a.jsx", "a.tsx"] {
        expect_loop(path, jsx, "push(x)", "for", 5, 1);
        expect_loop(path, jsx, "spin()", "while", 9, 1);
        expect_loop(path, jsx, "half", "", 0, 0);
        expect_loop(path, jsx, "it.name", ".map", 15, 1);
        expect_loop(path, jsx, "tail()", "", 0, 0);
    }
    // The class `[/]` and the escape `\/` don't end the regex.
    let re = "const r = /[/{]\\/{/;\nfor (;;) {\n  step();\n}\nend();\n";
    expect_loop("a.js", re, "step()", "for", 2, 1);
    expect_loop("a.js", re, "end()", "", 0, 0);

    // A Swift extended regex `#/ … /#` may span lines; its `}` stays inert.
    let sw = "for x in xs {\n  let r = #/\n    [}]\n  /#\n  f(x)\n}\ng()\n";
    expect_loop("a.swift", sw, "f(x)", "for", 1, 1);
    expect_loop("a.swift", sw, "g()", "", 0, 0);
    if let Some(e) = end_line("a.swift", sw, "f(x)") {
        assert_eq!(e, 6, "a.swift: for end line");
    }
}

/// TestBraceLoops_JSXClosingTagBeforeSlash.
#[test]
fn brace_loops_jsx_closing_tag_before_slash() {
    let repro = "for (;;) {\n  y = <p>\n  </p> // {\n}\nafter()\n";
    expect_loop("a.jsx", repro, "y = ", "for", 1, 1);
    expect_loop("a.jsx", repro, "after()", "", 0, 0);
    if let Some(e) = end_line("a.jsx", repro, "y = ") {
        assert_eq!(e, 4, "a.jsx: for end line");
    }

    let two = "const a = <p><b>x</b> <i>y</i></p>;\nfor (;;) {\n  step();\n}\nafter()\n";
    expect_loop("a.jsx", two, "step()", "for", 2, 1);
    expect_loop("a.jsx", two, "after()", "", 0, 0);

    let mp = "const a = <p><b>n</b> {xs.map((x) => <i>{x}</i>)}</p>;\nafter()\n";
    expect_loop("a.tsx", mp, "{x}", ".map", 1, 1);
    expect_loop("a.tsx", mp, "after()", "", 0, 0);
}

/// TestBraceLoops_JSXTextApostrophe.
#[test]
fn brace_loops_jsx_text_apostrophe() {
    let jsx =
        "for (;;) {\n  y = <p>Don't {a ? 'x' : 'y'}</p>;\n  z = <p>it's\n  {b} it's</p>;\n  step();\n}\nafter()\n";
    expect_loop("a.jsx", jsx, "step()", "for", 1, 1);
    expect_loop("a.jsx", jsx, "after()", "", 0, 0);

    let rs = "fn f<'a>(s: &'a [u8]) {\n  for c in s {\n    if *c == b'{' || *c == b'}' { g(); }\n    h(c);\n  }\n  done();\n}\n";
    expect_loop("a.rs", rs, "h(c)", "for", 2, 1);
    expect_loop("a.rs", rs, "g()", "for", 2, 1);
    expect_loop("a.rs", rs, "done()", "", 0, 0);
    let cc = "for (;;) {\n  if (c == L'}' || c == u8'x') { g(); }\n  h(1'000);\n}\ndone();\n";
    expect_loop("a.cpp", cc, "h(1", "for", 1, 1);
    expect_loop("a.cpp", cc, "done()", "", 0, 0);
}

/// TestBraceLoops_JSXTextDoubleQuote.
#[test]
fn brace_loops_jsx_text_double_quote() {
    for text in [r#"a "quote"#, r#"5" {x}"#, r#"5" {xs.map((x) => ("#] {
        let jsx = if text.ends_with('(') {
            format!("for (;;) {{\n  y = <p>{text}\n    <i>{{x}}</i>\n  ))}}</p>;\n  step();\n}}\nafter()\n")
        } else {
            format!("for (;;) {{\n  y = <p>{text}</p>;\n  step();\n}}\nafter()\n")
        };
        for path in ["a.jsx", "a.tsx", "a.js"] {
            expect_loop(path, &jsx, "step()", "for", 1, 1);
            expect_loop(path, &jsx, "after()", "", 0, 0);
        }
    }
    let js = "for (;;) {\n  if (a) return'{'\n  s = \"a\\\n  {\";\n  step();\n}\nafter()\n";
    expect_loop("a.js", js, "step()", "for", 1, 1);
    expect_loop("a.js", js, "after()", "", 0, 0);

    let rs = "fn f() {\n  for x in xs {\n    let s = \"a {\n    b\";\n    g(x);\n  }\n  done();\n}\n";
    expect_loop("a.rs", rs, "g(x)", "for", 2, 1);
    expect_loop("a.rs", rs, "done()", "", 0, 0);
    let php = "<?php\nforeach ($xs as $x) {\n  $s = \"a }\n  b\";\n  g($x);\n}\ndone();\n";
    expect_loop("a.php", php, "g($x)", "foreach", 2, 1);
    expect_loop("a.php", php, "done()", "", 0, 0);
}

/// TestBraceLoops_JSXTextContext.
#[test]
fn brace_loops_jsx_text_context() {
    for text in ["{u.name}'s", "José's", "'Quoted", "do's", r#"say "x"#] {
        let jsx = format!(
            "for (const u of us) {{\n  y = <p>{text} {{u.xs.map(x => (\n    <i>{{x}}</i>\n  ))}}</p>;\n  step();\n}}\nafter()\n"
        );
        for path in ["a.jsx", "a.tsx"] {
            expect_loop(path, &jsx, "<i>{x}", ".map", 2, 2);
            expect_loop(path, &jsx, "step()", "for", 1, 1);
            expect_loop(path, &jsx, "after()", "", 0, 0);
            if let Some(e) = end_line(path, &jsx, "step()") {
                assert_eq!(e, 6, "{path} {text:?}: for end line");
            }
        }
    }

    let attr = "function f(xs) {\n  if (a) return <a title=\"{ x\n  }\" k={xs.map(x => x)}>t/x</a>;\n".to_string()
        + "  const v = a ? <b>it's</b> : <>{xs.forEach(g)}</>;\n  for (;;) {\n    step();\n  }\n}\nafter()\n";
    expect_loop("a.jsx", &attr, "x => x", ".map", 3, 1);
    expect_loop("a.jsx", &attr, "(g)", ".forEach", 4, 1);
    expect_loop("a.jsx", &attr, "step()", "for", 5, 1);
    expect_loop("a.jsx", &attr, "after()", "", 0, 0);

    let gen = "const f = <T,>(x: T) => {\n  for (;;) {\n    g();\n  }\n};\nconst v = <Foo>bar;\nafter()\n";
    for path in ["a.tsx", "a.ts"] {
        expect_loop(path, gen, "g()", "for", 2, 1);
        expect_loop(path, gen, "after()", "", 0, 0);
    }

    for src in [
        "for (;;) {\n  y = <p>it's\n  g();\n}\nafter()\n",
        "x = <div>{a}\nfor (;;) {\n  g();\n}\nafter()\n",
        "x = <div>{a\nfor (;;) {\n  g();\n}\nafter()\n",
    ] {
        expect_loop("a.jsx", src, "g()", "for", nth_line(src, "for"), 1);
        expect_loop("a.jsx", src, "after()", "", 0, 0);
    }
}

fn nth_line(src: &str, needle: &str) -> i64 {
    src[..src.find(needle).unwrap()].matches('\n').count() as i64 + 1
}

/// TestBraceLoops_JSMinifiedStrings.
#[test]
fn brace_loops_js_minified_strings() {
    for src in [
        r#"import{a}from"https://esm.sh/x";for(;;){g()}"#,
        "import{a}from\"./x/\";for(;;){g()}\nfor (const x of xs) {\n  h(x);\n}\n",
        r#"import"./polyfill/";for(;;){g()}"#,
        r#"export*from"./a/";for(;;){g()}"#,
        r#"export default"{";for(;;){g()}"#,
    ] {
        for path in ["a.js", "a.mjs", "a.ts"] {
            expect_loop(path, src, "g()", "for", 1, 1);
            if src.contains("h(x)") {
                expect_loop(path, src, "h(x)", "for", 2, 1);
            }
        }
    }
    let stray = "a = b ' c; for (;;) { g(); } after();\n";
    for path in ["a.js", "a.ts"] {
        expect_loop(path, stray, "g()", "for", 1, 1);
        expect_loop(path, stray, "after()", "", 0, 0);
    }
    let prop = "const a = stats.in / 2; if (a) { for (;;) { g(); } } const b = a / 2; after();\n";
    for path in ["a.js", "a.ts"] {
        expect_loop(path, prop, "g()", "for", 1, 1);
        expect_loop(path, prop, "after()", "", 0, 0);
    }
}

/// TestBraceLoops_JSXFalseTags.
#[test]
fn brace_loops_jsx_false_tags() {
    let body = "export function C({us}) {\n  for (const u of us) {\n    out.push(<p>{u.name}'s {u.xs.map(x => (\n"
        .to_string()
        + "      <i>{x}</i>\n    ))}</p>);\n    step();\n  }\n  after();\n}\n";
    for head in [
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
    ] {
        let src = format!("{head}\n{body}");
        for path in ["a.tsx", "a.jsx"] {
            if head.starts_with("type") && path == "a.jsx" {
                continue;
            }
            expect_loop(path, &src, "<i>{x}", ".map", 4, 2);
            expect_loop(path, &src, "step()", "for", 3, 1);
            expect_loop(path, &src, "after()", "", 0, 0);
            if let Some(e) = end_line(path, &src, "step()") {
                assert_eq!(e, 8, "{path} {head:?}: for end line");
            }
        }
    }

    let js = "const m = 1<<i;\nconst f = x => \"<b>\" + x;\nfor (const y of ys) {\n  g(y);\n}\n".to_string()
        + "const h = \"</b></b>\";\nfor (;;) {\n  step();\n}\n";
    expect_loop("a.js", &js, "g(y)", "for", 3, 1);
    expect_loop("a.js", &js, "step()", "for", 7, 1);

    let src = format!("const v = a ? <b>{{x}}</b : 0;\n{body}");
    expect_loop("a.jsx", &src, "<i>{x}", ".map", 4, 2);
    expect_loop("a.jsx", &src, "step()", "for", 3, 1);
    expect_loop("a.jsx", &src, "after()", "", 0, 0);
}

/// TestBraceLoops_JSXLinear: elements after open frames don't copy the
/// frame stack, and a run of stray escaped quotes doesn't rescan the line.
#[test]
fn brace_loops_jsx_linear() {
    let n = 80000;
    let src = "(".repeat(n) + &"<a/>,".repeat(n);
    let start = Instant::now();
    analyze_path("a.jsx", src.as_bytes());
    let d = start.elapsed();
    assert!(d <= limit(Duration::from_secs(1)), "a.jsx: {n} open frames and elements took {d:?}");

    for q in ["\\\"", "\\'"] {
        let src = format!("x={}\ns = \"{{\" + '{{'; for (;;) {{ g(); }}\nafter();\n", q.repeat(n));
        let start = Instant::now();
        analyze_path("a.js", src.as_bytes());
        let d = start.elapsed();
        assert!(d <= limit(Duration::from_secs(1)), "a.js: {n} of {q} took {d:?}");
        expect_loop("a.js", &src, "g()", "for", 2, 1);
        expect_loop("a.js", &src, "after()", "", 0, 0);
    }
}

/// TestPythonLoops.
#[test]
fn python_loops() {
    let py = "def f(xs):\n    \"\"\"\n    for x in docstring:\n        not_a_loop()\n    \"\"\"\n    for x in xs:\n        fetch(x)\n\n        again(x)\n    after()\n    while ok(): step()\n";
    expect_loop("a.py", py, "not_a_loop", "", 0, 0);
    expect_loop("a.py", py, "fetch(x)", "for", 6, 1);
    expect_loop("a.py", py, "again(x)", "for", 6, 1);
    expect_loop("a.py", py, "after()", "", 0, 0);
    expect_loop("a.py", py, "step()", "while", 11, 1);
}

/// crlf_test.go TestCRLFMatchesLF: a CRLF file has the same loops, at the
/// same lines and columns, as its LF twin.
#[test]
fn crlf_matches_lf() {
    for (path, src) in [
        ("a.rb", "def f(items)\n  items.each do |x|\n    puts x + \\\n      1\n  end\n  while y\n    z\n  end\n  s = <<~EOS\n    text\n  EOS\n  [1].map { |v| v }\n  total = xs \\\n    .each do |v|\n    v\n  end\nend\n"),
        ("a.erb", "<% items.each do |x| %>\n  <%= x %>\n<% end %>\n"),
        ("a.py", "def f(xs):\n    for x in xs:\n\n        print(x)\n\n    while True:\n        break\n"),
        ("a.js", "function f(xs) {\n  for (const x of xs) {\n    g(`a\n${x}`);\n  }\n  xs.forEach(x => {\n    h(x);\n  });\n}\n"),
        ("a.go", "package a\n\nfunc f(xs []int) {\n\tfor _, x := range xs {\n\t\t_ = x\n\t}\n}\n"),
        ("a.c", "#define M(x) \\\n  ((x) + 1)\nint f(int n) {\n  while (n--) {\n    g();\n  }\n}\n"),
    ] {
        let lf = analyze_path(path, src.as_bytes());
        let crlf = analyze_path(path, src.replace('\n', "\r\n").as_bytes());
        assert!(!lf.is_empty(), "{path}: no loops found in the LF fixture");
        assert_eq!(lf, crlf, "{path}: CRLF loops differ");
    }
}
