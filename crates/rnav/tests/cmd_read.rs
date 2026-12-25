//! The read commands (focus, orient, files) end to end.
mod common;
use common::*;

/// Focus shows a CRLF file's lines without their \r, and leaves the file as
/// it is.
#[test]
fn focus_crlf_display() {
    let src = "package p\r\n\r\n// F doc.\r\nfunc F() int {\r\n\treturn 1\r\n}\r\n";
    let r = Repo::plain("crlf", &[("a.go", src)]);
    for target in [&["a.go"][..], &["a.go:F"], &["a.go:4"], &["a.go:1-6"], &["F"], &["a.go:F", "--pad", "1"]] {
        let run = r.rnav(&[&["focus"][..], target].concat());
        run.ok();
        assert!(!run.stdout.contains('\r'), "focus {target:?} shows \\r:\n{:?}", run.stdout);
        assert!(run.stdout.contains("return 1"), "focus {target:?}: body missing:\n{}", run.out());
    }
    assert_eq!(r.read("a.go"), src, "display changed the file");
}

/// Focus on an absolute address outside the repo.
#[test]
fn focus_absolute_addr_outside_repo() {
    let r = Repo::plain("absfocus", &[("in.go", "package p\n")]);
    let other = r.base.join("x.go");
    std::fs::write(&other, "package q\n\nfunc Far() int { return 1 }\n").unwrap();
    let run = r.rnav(&["focus", &format!("{}:Far", other.display())]);
    run.ok();
    assert!(run.stdout.contains("func Far() int"), "{}", run.out());
}

const WORKFLOW_YAML: &str = "name: Deploy
on:
  push:
    branches: [main]
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Build image
        run: docker build .
  deploy:
    needs: build
    steps:
      - name: Verify rollout
        run: |
          kubectl rollout status deploy/app
      - name: Notify
        run: echo done
";

/// A workflow step by its qualified path, its quoted forms, a unique trailing
/// path; the region is the step's block; a unique leaf resolves, a shared one
/// ballots.
#[test]
fn focus_yaml_addresses() {
    let wf = ".github/workflows/deploy.yml";
    let r = Repo::bare("yaml");
    r.write(wf, WORKFLOW_YAML);
    for addr in [
        "jobs.deploy.steps[Verify rollout]",
        r#"jobs.deploy.steps["Verify rollout"]"#,
        "jobs.deploy.steps['Verify rollout']",
        "deploy.steps[Verify rollout]",
        "Verify rollout",
    ] {
        let run = r.rnav(&["focus", &format!("{wf}:{addr}")]);
        assert_eq!(run.code, 0, "focus {wf}:{addr}: {}", run.stderr);
        let head = format!("{wf}:15-17  item jobs.deploy.steps[Verify rollout]\n");
        assert!(
            run.stdout.starts_with(&head)
                && run.stdout.contains("kubectl rollout status")
                && !run.stdout.contains("Notify"),
            "focus {wf}:{addr} printed\n{}",
            run.stdout
        );
    }
    let run = r.rnav(&["focus", &format!("{wf}:deploy")]);
    assert!(run.stdout.starts_with(&format!("{wf}:12-19  key jobs.deploy\n")), "focus {wf}:deploy:\n{}", run.stdout);
    let run = r.rnav(&["focus", &format!("{wf}:steps")]);
    assert!(
        run.code != 0 && run.stderr.contains("jobs.build.steps") && run.stderr.contains("jobs.deploy.steps"),
        "focus {wf}:steps should ballot both steps keys: {run:?}"
    );
}

/// A short workflow shows its source and lists the addresses; a long one
/// prints the outline, one qualified name per row.
#[test]
fn focus_yaml_outline() {
    let wf = "deploy.yml";
    let r = Repo::bare("yamlout");
    r.write(wf, WORKFLOW_YAML);
    let run = r.rnav(&["focus", wf]);
    assert!(run.stdout.contains("1\tname: Deploy"), "short file should render source:\n{}", run.stdout);
    for want in ["addresses (rnav focus 'deploy.yml:<name>')", "item  jobs.deploy.steps[Verify rollout]"] {
        assert!(run.stderr.contains(want), "short-file stderr missing {want:?}:\n{}", run.stderr);
    }
    let mut long = format!("{WORKFLOW_YAML}  lint:\n    steps:\n");
    for i in 0..60 {
        long += &format!("      - name: Check {i}\n        run: make check-{i}\n");
    }
    r.write(wf, &long);
    let run = r.rnav(&["focus", wf]);
    for want in
        ["key   jobs.deploy\n", "item  jobs.deploy.steps[Verify rollout]\n", "item  jobs.lint.steps[Check 59]\n"]
    {
        assert!(run.stdout.contains(want), "long-file outline missing {want:?}:\n{}", run.stdout);
    }
    assert!(!run.stdout.contains("kubectl"), "long-file outline should not render source:\n{}", run.stdout);
}

/// ERB sections and renders resolve as addresses.
#[test]
fn focus_erb_addresses() {
    let view = "app/views/products/show.html.erb";
    let src = "<% content_for :sidebar do %>\n  <%= render \"shared/nav\" %>\n<% end %>\n<% @products.each do |product| %>\n  <%= render product %>\n<% end %>\n";
    let r = Repo::bare("erb");
    r.write(view, src);
    for (addr, head) in [
        ("content_for:sidebar", "1-3  section content_for:sidebar\n"),
        ("sidebar", "1-3  section content_for:sidebar\n"),
        ("@products.each", "4-6  block @products.each\n"),
        ("render:shared/nav", "2-2  render render:shared/nav\n"),
    ] {
        let run = r.rnav(&["focus", &format!("{view}:{addr}")]);
        assert!(run.stdout.starts_with(&format!("{view}:{head}")), "focus {view}:{addr}: {run:?}");
    }
}

/// A YAML key never competes with code symbols in bare-name resolution (it is
/// not in the repo-wide index).
#[test]
fn orient_skips_file_scoped_names() {
    let r = Repo::plain("filescoped", &[("deploy.yml", WORKFLOW_YAML), ("x.go", "package p\n\nfunc F() {}\n")]);
    let run = r.rnav(&["orient", "deploy"]);
    assert!(!run.stdout.contains("deploy.yml"), "a YAML key reached the index:\n{}", run.out());
    let run = r.rnav(&["orient", "F"]);
    assert!(run.stdout.contains("x.go"), "{}", run.out());
}

/// Container:member resolves a lexically nested member (Ruby) and a
/// receiver-declared one outside the type's span (Go), not a same-named free
/// function; a non-member resolves to nothing.
#[test]
fn focus_container_member() {
    let ruby = "class TemperatureDecisionService\n  def decision\n    :idle\n  end\nend\n";
    let go = "package p\ntype Plan struct {\n\tHunks []int\n}\nfunc (p *Plan) Fingerprint() string { return \"\" }\nfunc Fingerprint() string { return \"free function\" }\n";
    let r = Repo::plain("member", &[("svc.rb", ruby), ("plan.go", go)]);
    let run = r.rnav(&["focus", "TemperatureDecisionService:decision"]);
    run.ok();
    assert!(run.stdout.contains("def decision"), "{}", run.out());
    let run = r.rnav(&["focus", "Plan:Fingerprint"]);
    run.ok();
    assert!(
        run.stdout.contains("func (p *Plan) Fingerprint()") && !run.stdout.contains("free function"),
        "{}",
        run.out()
    );
    let run = r.rnav(&["focus", "Plan:decision"]);
    assert_ne!(run.code, 0, "Plan:decision resolved: {}", run.out());
}

/// Sym1-Sym2 spans, reversed input normalised to file order; a half that does
/// not resolve is not a range.
#[test]
fn focus_symbol_range() {
    let r = Repo::plain("symrange", &[("x.go", "package p\n\nfunc alpha() {}\n\nfunc beta() {}\n\nfunc gamma() {}\n")]);
    for spec in ["alpha-gamma", "gamma-alpha"] {
        let run = r.rnav(&["focus", &format!("x.go:{spec}")]);
        run.ok();
        assert!(run.stdout.starts_with("x.go:3-7  function alpha … function gamma\n"), "{spec}: {}", run.stdout);
    }
    for spec in ["alpha-nosuch", "nosuch-gamma", "nosuch-alsonot"] {
        assert_ne!(r.rnav(&["focus", &format!("x.go:{spec}")]).code, 0, "{spec} resolved");
    }
}

/// A hit names its enclosing symbol, free functions included; the package
/// clause has none; a context region lists the symbols it spans, and nearby
/// hits merge into one region.
#[test]
fn files_hit_symbols_and_regions() {
    let r = Repo::plain(
        "hitsym",
        &[("x.go", "package p\n\nfunc alpha() {\n\tprintln(1)\n}\n\nfunc beta() {}\n\nfunc gamma() {}\n")],
    );
    let run = r.rnav(&["files", "--context", "0", "println"]);
    assert!(run.stdout.contains("x.go:4 [alpha]"), "{}", run.out());
    let run = r.rnav(&["files", "--context", "0", "package"]);
    assert!(run.stdout.contains("x.go:1  package p"), "package clause annotated: {}", run.out());
    let run = r.rnav(&["files", "--context", "3", "println"]);
    assert!(run.stdout.contains("x.go:1-7  [alpha, beta]"), "{}", run.out());
    // Hits on lines 3, 7 and 9: at ±1 the first window (2-4) stays apart
    // from 6-8, which merges with 8-10; at ±2 all three overlap.
    let run = r.rnav(&["files", "--context", "1", "func"]);
    assert!(
        run.stdout.contains("x.go:2-4  [alpha]") && run.stdout.contains("x.go:6-10  [beta, gamma]"),
        "{}",
        run.out()
    );
    assert!(run.out().contains("2 regions"), "{}", run.out());
    let run = r.rnav(&["files", "--context", "2", "func"]);
    assert!(run.stdout.contains("[alpha, beta, gamma]") && run.out().contains("1 regions"), "{}", run.out());
}

/// --in narrows fulltext hits.
#[test]
fn files_in_scope() {
    let r = Repo::plain(
        "filesin",
        &[
            ("a/x.go", "package a\n\nvar needle = 1\n"),
            ("b/y.go", "package b\n\nvar needle = 2\n"),
            ("b/sub/z.go", "package sub\n\nvar needle = 3\n"),
        ],
    );
    let out = r.rnav(&["files", "needle", "--in", "b"]).stdout;
    assert!(!out.contains("a/x.go") && out.contains("b/y.go") && out.contains("b/sub/z.go"), "files --in b:\n{out}");
}

/// --word wants '->D', not '->Data'.
#[test]
fn files_word() {
    let r = Repo::plain("word", &[("a.c", "x->D = 1;\n"), ("b.c", "x->Data = 1;\n")]);
    let out = r.rnav(&["files", "--word", "--context", "0", "--", "->D"]).stdout;
    assert!(out.contains("a.c:1") && !out.contains("b.c"), "{out}");
}

#[test]
fn focus_container_member_resolves_across_struct_and_impl() {
    let r = Repo::plain(
        "rustmember",
        &[(
            "lib.rs",
            "pub struct Engine {\n    pub n: i32,\n}\nimpl Engine {\n    pub fn compute(&self) -> i32 { self.n }\n}\n",
        )],
    );
    let run = r.rnav(&["focus", "Engine:compute"]);
    run.ok();
    assert!(run.stdout.contains("pub fn compute"), "{}", run.stdout);
}

/// An ERB loop tags its body; the receiver line and framework iteration
/// (collection renders) stay untagged.
#[test]
fn files_erb_loop_tags() {
    let r = Repo::bare("looptag");
    for (p, src) in [
        (
            "app/views/albums/index.html.erb",
            "<% @albums.each do |album| %>\n  <%= album.photos.count %>\n<% end %>\n<%= render partial: \"album_card\",\n           collection: @albums %>\n<%= album_summary %>\n",
        ),
        ("app/views/albums/show.html.erb", "<%= render @album.photos %>\n"),
        ("app/views/albums/_album_card.html.erb", "<div><%= album_card.owner.name %></div>\n"),
        ("app/views/photos/_photo.html.erb", "<%= photo.comments.size %>\n"),
        ("app/views/shared/_footer.html.erb", "<%= Setting.first.footer %>\n"),
    ] {
        r.write(p, src);
    }
    let tagged = |pat: &str| r.rnav(&["files", "--context", "0", pat]).stdout;
    let out = tagged("album.photos.count");
    assert!(out.contains("index.html.erb:2 [@albums.each] [in loop: .each L1]"), "{out}");
    for pat in ["@albums.each", "collection: @albums", "album_summary", "album_card.owner"] {
        let out = tagged(pat);
        assert!(out.contains(".erb:") && !out.contains("in loop"), "{pat}: {out}");
    }
}

/// A bare name with two definitions prints a ballot of addresses instead of
/// guessing.
#[test]
fn focus_ambiguous_name_ballots() {
    let r = Repo::plain(
        "ambig",
        &[("balancer.c", "\n\nstruct Balancer { int n; };\n"), ("balancer.h", "\n\n\ntypedef int Balancer;\n")],
    );
    let run = r.rnav(&["focus", "Balancer"]);
    assert_ne!(run.code, 0);
    for want in [
        "\"Balancer\" has 2 definitions",
        "rnav focus balancer.c:Balancer",
        "rnav focus balancer.h:Balancer",
        "line 3",
        "line 4",
    ] {
        assert!(run.stderr.contains(want), "ballot missing {want:?}:\n{}", run.stderr);
    }
}

/// Every `"file":"…"` value in a JSON line.
fn json_files(line: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut rest = line;
    while let Some(i) = rest.find("\"file\":\"") {
        rest = &rest[i + 8..];
        let end = rest.find('"').unwrap();
        v.push(rest[..end].to_string());
        rest = &rest[end..];
    }
    v
}

#[test]
fn refs_syntax_is_opt_in_and_uses_snapshot_bytes() {
    let src = "def run():\r\n    return client.fetch('π,β',\r\n        nested(1, 2),)\r\n";
    let r = Repo::git_repo("syntax", &[("client.py", src)]);
    let read = |flag| {
        let run = r.rnav(&["refs", "fetch", flag]);
        run.ok();
        serde_json::from_str::<serde_json::Value>(&run.stdout).unwrap()
    };
    let plain = read("--json");
    let mut full = read("--syntax");
    let detail = full["candidates"][0].as_object_mut().unwrap().remove("syntax").unwrap();
    assert_eq!(plain, full);
    assert_eq!(detail["receiver"], "client");
    assert_eq!(detail["scope"], "run");
    assert_eq!(detail["kind"], "call");
    let spans = detail["arguments"].as_array().unwrap();
    assert_eq!(spans.len(), 2);
    for (span, expected) in spans.iter().zip(["'π,β'", "nested(1, 2)"]) {
        let start = span[0].as_u64().unwrap() as usize;
        let end = span[1].as_u64().unwrap() as usize;
        assert_eq!(&src[start..end], expected);
    }
}

/// Every --json output carries schema 1, and its paths are repo-relative
/// slash form even when rnav runs from a subdirectory.
#[test]
fn json_outputs_schema_and_relative_paths() {
    let r = Repo::git_repo("json", &[("a.go", "package a\n\nfunc Baz() {}\n")]);
    r.write("sub/b.go", "package a\n\nfunc useBaz() { Baz() }\n");
    let sub = r.path("sub");
    let check = |name: &str, line: &str, paths: Vec<String>| {
        assert!(line.contains("\"schema\":1"), "{name}: schema missing: {line}");
        assert!(!paths.is_empty(), "{name}: no paths: {line}");
        for p in paths {
            assert!(
                !p.is_empty() && !p.starts_with('/') && !p.contains('\\') && !p.starts_with(".."),
                "{name}: path {p:?}"
            );
        }
    };
    let out = r.run(&sub, &["files", "Baz", "--json"], None, &[]).stdout;
    check("files", out.trim(), json_files(&out));
    let out = r.run(&sub, &["files", "**/*.go", "--json"], None, &[]).stdout;
    let i = out.find("\"files\":[").expect("files glob: no file list") + 9;
    let list: Vec<String> =
        out[i..i + out[i..].find(']').unwrap()].split(',').map(|s| s.trim_matches('"').to_string()).collect();
    check("files glob", out.trim(), list);
    let out = r.run(&sub, &["refs", "Baz", "--json"], None, &[]).stdout;
    check("refs", out.trim(), json_files(&out));
    let out = r.run(&sub, &["changed", "--json"], None, &[]).stdout;
    assert!(!out.trim().is_empty(), "changed: no output");
    for l in out.trim().lines() {
        check("changed", l, json_files(l));
    }
}
