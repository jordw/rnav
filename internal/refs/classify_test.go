package refs

import (
	"strings"
	"testing"
)

// classes renders the class of every word-bounded occurrence of name in src,
// in source order: "c" code, "m" comment, "s" string, with "!" for suspect.
func classes(path, src, name string) string {
	var b strings.Builder
	for _, o := range scanFile(path, []byte(src), name) {
		b.WriteByte("cms"[o.Class])
		if o.Suspect {
			b.WriteByte('!')
		}
	}
	return b.String()
}

func TestClassify_Repros(t *testing.T) {
	for _, tc := range []struct {
		name, path, src, want string
	}{
		{"rust lifetimes", "a.rs",
			"pub fn use_val<'a>(x: &'a MyType) -> &'a MyType { x }\nfn f() -> MyType { MyType }\n", "cccc"},
		{"rust labels and chars", "a.rs",
			"'outer: loop { let c = 'x'; let n = '\\n'; let u = '\\u{1F600}'; let e = 'é'; MyType; break 'outer; }\n// MyType\nlet s = \"MyType\";\n",
			"cms"},
		{"rust byte char", "a.rs", "let b = b'\\''; MyType\n", "c"},
		{"rust raw strings", "a.rs",
			"let s = r#\"a \"MyType\" b\"#; let t = r\"MyType\\\"; let u = br##\"MyType\"##; MyType\n", "sssc"},
		{"rust nested block comment", "a.rs", "/* a /* MyType */ MyType */ MyType\n", "mmc"},
		{"go raw string with backslashes", "a.go",
			"msg := `path\\to\\` + greetHelper(name)\nx := greetHelper(y) // greetHelper\n", "ccm"},
		{"go raw multi-line", "a.go", "s := `a\ngreetHelper\n` + greetHelper()\n", "sc"},
		{"ts template interpolation", "a.ts", "const s = `val ${foo()} end foo`;\nfoo();\n", "csc"},
		{"ts nested templates", "a.ts",
			"const s = `a ${ `b ${foo} foo` + {x: foo}.x } c foo`; foo\n", "cscsc"},
		{"ts template braces in strings", "a.ts", "const s = `${ \"}\" + foo } foo`; foo\n", "csc"},
		{"ts regex literals with quotes", "a.ts",
			"const r = /\"/g; foo(); const s = x.replace(/'[^']*'/, foo); if (ok) { return /foo\\//.test(foo) }\n", "ccsc"},
		{"ts division is not a regex", "a.ts", "const d = a / foo / 2; const e = (b) / foo / 3; // foo\n", "ccm"},
		{"ts regex after a comment and in a template", "a.ts", "x = /* c */ /'/; `${/'/.test(foo)} foo`; foo\n", "csc"},
		{"tsx jsx apostrophes and tags", "a.tsx", "const e = <A x={1} /><b>don't</b>; foo('foo')\n", "cs"},
		{"cpp digit separators", "a.cpp", "int n = 1'000 + bar(); int m = 0xFF'FF'FF + bar(); char c = 'b'; bar\n", "ccc"},
		{"cpp char prefixes", "a.cpp", "auto c = u8'x'; auto d = L'y'; bar(\"bar\");\n", "cs"},
		{"cpp raw string", "a.cpp", "auto s = R\"x(bar \" )\" bar)x\"; bar();\n", "ssc"},
		{"python docstring", "a.py",
			"def f():\n    \"\"\"Docs.\n\n    greet is mentioned here\n    \"\"\"\n    return greet()\n", "sc"},
		{"python single-quoted triple and prefixes", "a.py",
			"x = '''\ngreet\n'''\ny = rb'greet' + f\"greet\" + Rb\"\"\"\ngreet\"\"\"\ngreet()\n", "ssssc"},
		{"python f-string fields are code", "a.py",
			"s = f\"{greet()} greet {x:{greet}} {{greet}}\"\ngreet\n", "cscsc"},
		{"python f-string nested quotes (PEP 701)", "a.py",
			"s = f'{' '.join(greet)} greet' + rf\"\"\"\n{greet!r:#x} greet\"\"\"; greet\n", "cscsc"},
		{"python t-string", "a.py", "s = t'{greet} greet'; greet\n", "csc"},
		{"python hash in string", "a.py", "s = '#' + greet  # greet\n", "cm"},
		{"php hash comment", "a.php", "<?php\n# greet\n#[Attr(greet)]\ngreet();\n", "mcc"},
		{"php heredoc", "a.php", "$s = <<<EOT\ngreet here\n  EOT;\ngreet();\n", "sc"},
		{"ruby heredoc", "a.rb", "s = <<~EOS.strip\n  greet\n  EOS\ngreet\nx << greet\n", "scc"},
		{"ruby block comment", "a.rb", "=begin\ngreet\n=end\ngreet\n", "mc"},
		{"shell", "a.sh", "echo ${#greet} $# # greet\ncat <<'EOF'\ngreet\nEOF\necho 'it\\'; greet\n", "cmsc"},
		{"lua long strings", "a.lua", "--[==[ greet ]==]\nlocal s = [[greet]] .. greet -- greet\n", "mscm"},
		{"csharp verbatim and raw", "a.cs",
			"var a = @\"C:\\\" + Foo; var b = $@\"x\"\"Foo\"\"\"; var c = \"\"\"\nFoo \"\" \n\"\"\"; Foo();\n", "cssc"},
		{"kotlin triple and backticks", "a.kt", "val s = \"\"\"Foo \"quoted\" \"\"\"; `Foo`(); Foo\n", "scc"},
		{"java text block", "a.java", "String s = \"\"\"\n  Foo\n  \"\"\"; Foo x;\n", "sc"},
		{"swift raw string", "a.swift", "let s = #\"Foo \"x\" \"#; Foo()\n", "sc"},
		{"scala symbol and char", "a.scala", "val s = 'sym; val c = 'c'; Foo('Foo)\n", "cc"},
		{"zig multiline and quoted ident", "a.zig", "const s =\n    \\\\Foo\n;\nconst @\"Foo\" = Foo;\n", "scc"},
		{"yaml", "a.yml", "name: don't Foo # Foo\nx: 'Foo'\n", "cms"},
		{"unknown extension keeps the old guess", "a.txt", "don't Foo\n", "s"},
	} {
		name := "MyType"
		for _, n := range []string{"greetHelper", "foo", "bar", "greet", "Foo"} {
			if strings.Contains(tc.src, n) {
				name = n
				break
			}
		}
		if got := classes(tc.path, tc.src, name); got != tc.want {
			t.Errorf("%s: classes of %s = %q, want %q", tc.name, name, got, tc.want)
		}
	}
}

// An unclosed string in a known language marks its occurrences suspect; the
// generic fallback never does (prose apostrophes are routine there).
func TestClassify_Suspect(t *testing.T) {
	if got := classes("a.go", "x := \"open Foo\nFoo()\n", "Foo"); got != "s!c" {
		t.Errorf("unterminated go string: %q, want %q", got, "s!c")
	}
	if got := classes("a.txt", "x := \"open Foo\nFoo()\n", "Foo"); got != "sc" {
		t.Errorf("generic file: %q, want %q", got, "sc")
	}
}
