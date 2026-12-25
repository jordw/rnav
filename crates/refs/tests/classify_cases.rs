//! The classifier and the occurrence scan (the walk's skips are tested in
//! rnav's refscmd/find_cases.rs), plus a fixed fuzz run: the seed set and
//! 20,000 fixed splices of it. The Go-classifier seeds are in
//! go_scanner_diff.rs.
use refs::classify::{self, Lang};
use refs::{class_of, classified_ranges, lang_for, name_occurrences, scan_file, Class, LineTable, Range};

/// Runs `f` on a 512 KiB stack to prove the classifier uses O(1) call stack.
fn big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(512 << 10).spawn(f).unwrap().join().unwrap()
}

#[test]
fn deep_nesting_classifier_constant_stack() {
    big_stack(|| {
        let ts = b"`${".repeat(350_000);
        let _ = classified_ranges(&ts, lang_for(b"a.ts"));
        let py = b"f\"{".repeat(350_000);
        let _ = classified_ranges(&py, lang_for(b"a.py"));
    });
}

/// `classes`: the class of every word-bounded occurrence of name in src, in
/// source order: "c" code, "m" comment, "s" string, "!" after a suspect one.
fn classes(path: &str, src: &str, name: &str) -> String {
    let mut b = String::new();
    for o in scan_file(lang_for(path.as_bytes()), src.as_bytes(), name.as_bytes()) {
        b.push(match o.class {
            Class::Code => 'c',
            Class::Comment => 'm',
            Class::String => 's',
        });
        if o.suspect {
            b.push('!');
        }
    }
    b
}

/// Classes of known-tricky snippets, per language.
#[test]
fn classify_repros() {
    let cases: &[(&str, &str, &str, &str)] = &[
        ("rust lifetimes", "a.rs",
            "pub fn use_val<'a>(x: &'a MyType) -> &'a MyType { x }\nfn f() -> MyType { MyType }\n", "cccc"),
        ("rust labels and chars", "a.rs",
            "'outer: loop { let c = 'x'; let n = '\\n'; let u = '\\u{1F600}'; let e = 'é'; MyType; break 'outer; }\n// MyType\nlet s = \"MyType\";\n",
            "cms"),
        ("rust byte char", "a.rs", "let b = b'\\''; MyType\n", "c"),
        ("rust raw strings", "a.rs",
            "let s = r#\"a \"MyType\" b\"#; let t = r\"MyType\\\"; let u = br##\"MyType\"##; MyType\n", "sssc"),
        ("rust nested block comment", "a.rs", "/* a /* MyType */ MyType */ MyType\n", "mmc"),
        ("go raw string with backslashes", "a.go",
            "msg := `path\\to\\` + greetHelper(name)\nx := greetHelper(y) // greetHelper\n", "ccm"),
        ("go raw multi-line", "a.go", "s := `a\ngreetHelper\n` + greetHelper()\n", "sc"),
        ("ts template interpolation", "a.ts", "const s = `val ${foo()} end foo`;\nfoo();\n", "csc"),
        ("ts nested templates", "a.ts",
            "const s = `a ${ `b ${foo} foo` + {x: foo}.x } c foo`; foo\n", "cscsc"),
        ("ts template braces in strings", "a.ts", "const s = `${ \"}\" + foo } foo`; foo\n", "csc"),
        ("ts regex literals with quotes", "a.ts",
            "const r = /\"/g; foo(); const s = x.replace(/'[^']*'/, foo); if (ok) { return /foo\\//.test(foo) }\n", "ccsc"),
        ("ts division is not a regex", "a.ts", "const d = a / foo / 2; const e = (b) / foo / 3; // foo\n", "ccm"),
        ("ts regex after a comment and in a template", "a.ts", "x = /* c */ /'/; `${/'/.test(foo)} foo`; foo\n", "csc"),
        ("tsx jsx apostrophes and tags", "a.tsx", "const e = <A x={1} /><b>don't</b>; foo('foo')\n", "cs"),
        ("cpp digit separators", "a.cpp", "int n = 1'000 + bar(); int m = 0xFF'FF'FF + bar(); char c = 'b'; bar\n", "ccc"),
        ("cpp char prefixes", "a.cpp", "auto c = u8'x'; auto d = L'y'; bar(\"bar\");\n", "cs"),
        ("cpp raw string", "a.cpp", "auto s = R\"x(bar \" )\" bar)x\"; bar();\n", "ssc"),
        ("python docstring", "a.py",
            "def f():\n    \"\"\"Docs.\n\n    greet is mentioned here\n    \"\"\"\n    return greet()\n", "sc"),
        ("python single-quoted triple and prefixes", "a.py",
            "x = '''\ngreet\n'''\ny = rb'greet' + f\"greet\" + Rb\"\"\"\ngreet\"\"\"\ngreet()\n", "ssssc"),
        ("python f-string fields are code", "a.py",
            "s = f\"{greet()} greet {x:{greet}} {{greet}}\"\ngreet\n", "cscsc"),
        ("python f-string nested quotes (PEP 701)", "a.py",
            "s = f'{' '.join(greet)} greet' + rf\"\"\"\n{greet!r:#x} greet\"\"\"; greet\n", "cscsc"),
        ("python t-string", "a.py", "s = t'{greet} greet'; greet\n", "csc"),
        ("python hash in string", "a.py", "s = '#' + greet  # greet\n", "cm"),
        ("php hash comment", "a.php", "<?php\n# greet\n#[Attr(greet)]\ngreet();\n", "mcc"),
        ("php heredoc", "a.php", "$s = <<<EOT\ngreet here\n  EOT;\ngreet();\n", "sc"),
        ("ruby heredoc", "a.rb", "s = <<~EOS.strip\n  greet\n  EOS\ngreet\nx << greet\n", "scc"),
        ("ruby block comment", "a.rb", "=begin\ngreet\n=end\ngreet\n", "mc"),
        ("shell", "a.sh", "echo ${#greet} $# # greet\ncat <<'EOF'\ngreet\nEOF\necho 'it\\'; greet\n", "cmsc"),
        ("lua long strings", "a.lua", "--[==[ greet ]==]\nlocal s = [[greet]] .. greet -- greet\n", "mscm"),
        ("csharp verbatim and raw", "a.cs",
            "var a = @\"C:\\\" + Foo; var b = $@\"x\"\"Foo\"\"\"; var c = \"\"\"\nFoo \"\" \n\"\"\"; Foo();\n", "cssc"),
        ("kotlin triple and backticks", "a.kt", "val s = \"\"\"Foo \"quoted\" \"\"\"; `Foo`(); Foo\n", "scc"),
        ("java text block", "a.java", "String s = \"\"\"\n  Foo\n  \"\"\"; Foo x;\n", "sc"),
        ("swift raw string", "a.swift", "let s = #\"Foo \"x\" \"#; Foo()\n", "sc"),
        ("scala symbol and char", "a.scala", "val s = 'sym; val c = 'c'; Foo('Foo)\n", "cc"),
        ("zig multiline and quoted ident", "a.zig", "const s =\n    \\\\Foo\n;\nconst @\"Foo\" = Foo;\n", "scc"),
        ("yaml", "a.yml", "name: don't Foo # Foo\nx: 'Foo'\n", "cms"),
        ("unknown extension keeps the old guess", "a.txt", "don't Foo\n", "s"),
    ];
    let mut bad = Vec::new();
    for &(name, path, src, want) in cases {
        let n = ["greetHelper", "foo", "bar", "greet", "Foo"].into_iter().find(|n| src.contains(n)).unwrap_or("MyType");
        let got = classes(path, src, n);
        if got != want {
            bad.push(format!("{name}: classes of {n} = {got:?}, want {want:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// An unclosed string in a known language marks its
/// occurrences suspect; the generic fallback never does.
#[test]
fn classify_suspect() {
    assert_eq!(classes("a.go", "x := \"open Foo\nFoo()\n", "Foo"), "s!c", "unterminated go string");
    assert_eq!(classes("a.txt", "x := \"open Foo\nFoo()\n", "Foo"), "sc", "generic file");
}

/// scan_file classifies each occurrence as code, comment or string.
#[test]
fn scan_file_classifies() {
    let src = r#"package p

// compute is the thing — compute mentioned in a comment.
func compute() int { return 1 }

func caller() int {
	x := compute()        // a real call, plus compute in this trailing comment
	s := "compute ran"    // compute inside a string literal
	return x + compute()  // another real call
}
"#;
    let occ = scan_file(lang_for(b"f.go"), src.as_bytes(), b"compute");
    let count = |c: Class| occ.iter().filter(|o| o.class == c).count();
    assert_eq!(count(Class::Code), 3, "code: def + 2 calls");
    // line 3 twice, line 7 and line 8 trailing: line 8 holds a string AND a
    // comment occurrence, which the classifier must split.
    assert_eq!(count(Class::Comment), 4, "comment occurrences");
    assert_eq!(count(Class::String), 1, "string occurrences");
}

#[test]
fn name_occurrences_word_bounded() {
    let got = name_occurrences(b"compute computer recompute compute_x compute", b"compute");
    assert_eq!(got.len(), 2, "word-bounded matches (offsets {got:?})");
}

/// The classifier table per file extension, generic for an unknown one.
#[test]
fn lang_for_cases() {
    for (path, want) in [
        ("a.py", &classify::PYTHON),
        ("a.go", &classify::GO),
        ("a.unknown", &classify::GENERIC),
        ("x/Rakefile", &classify::RUBY),
        ("a.mjs", &classify::JS),
        ("a.cts", &classify::JS),
        ("a.kts", &classify::KOTLIN),
        ("a.HPP", &classify::CPP),
        ("a.rake", &classify::RUBY),
    ] {
        let got = lang_for(path.as_bytes());
        assert!(std::ptr::eq(got, want), "lang_for({path}) = {}, want {}", got.name, want.name);
    }
}

/// Byte offsets to (line, column).
#[test]
fn line_table() {
    let lt = LineTable::new(b"aaa\nbb\nc");
    assert_eq!(lt.locate(0), (1, 1));
    assert_eq!(lt.locate(4), (2, 1));
    assert_eq!(lt.locate(7).0, 3);
}

// ------------------------------------------------------- fuzz, fixed runs

/// Every classifier table, by name, generic last.
fn all_langs() -> Vec<&'static Lang> {
    use classify::*;
    let mut v: Vec<&'static Lang> = vec![
        &C, &CPP, &CS, &GO, &JAVA, &JS, &KOTLIN, &LUA, &PHP, &PYTHON, &RUBY, &RUST, &SCALA, &SHELL, &SWIFT, &YAML, &ZIG,
    ];
    v.sort_by_key(|l| l.name);
    v.push(&GENERIC);
    v
}

const CLASSIFY_SEEDS: &[&[u8]] = &[
    b"",
    b"'",
    b"\"",
    b"`",
    b"/*",
    b"//",
    b"#",
    b"--[[",
    b"[[",
    b"<<EOF\n",
    b"<<<'X'\n",
    b"=begin\n",
    b"r#\"",
    b"R\"(",
    b"@\"",
    b"$@\"",
    b"\"\"\"",
    b"'''",
    b"f'{",
    b"f\"{x:{y}}\"",
    b"rf'''{a!r:#x}'''",
    b"`${`${",
    b"`${'}'}`",
    b"x = /\"/g",
    b"</a>",
    b"<A />",
    b"a / b / c",
    b"return /'/",
    b"'a",
    b"'\\u{1F600}'",
    b"b'\\''",
    b"1'000",
    b"#\"x\"#",
    b"#\"\"\"\nx\"\"\"#",
    b"\\\\line\n",
    b"@\"q\"",
    b"key: don't 'x'",
    b"${#x} $#",
    b"\xff\xfe'\"",
    b"s := `a\r\nb`",
    b"/* /* */ */",
    b"--[==[ x ]==]",
];

/// Ranges in bounds, non-empty, sorted and disjoint (class_of's
/// early exit relies on it).
fn check_ranges(n: usize, rs: &[Range]) -> Result<(), String> {
    let mut prev = 0;
    for (k, r) in rs.iter().enumerate() {
        if r.end > n || r.start >= r.end {
            return Err(format!("range {k} [{},{}) bad for len {n}", r.start, r.end));
        }
        if r.start < prev {
            return Err(format!("range {k} [{},{}) starts before the previous end {prev}", r.start, r.end));
        }
        prev = r.end;
    }
    Ok(())
}

fn check_all(src: &[u8], langs: &[&'static Lang]) {
    for lg in langs {
        let rs = classified_ranges(src, lg);
        if let Err(e) = check_ranges(src.len(), &rs) {
            panic!("{}: {e}\nsrc: {:?}", lg.name, String::from_utf8_lossy(src));
        }
        // class_of agrees with a linear lookup on every byte
        for off in 0..src.len() {
            let want =
                rs.iter().find(|r| off >= r.start && off < r.end).map_or((Class::Code, false), |r| (r.class, r.open));
            assert_eq!(class_of(off, &rs), want, "{}: class_of({off})", lg.name);
        }
    }
}

/// The fuzz seed corpus: no panic, ranges well-formed, every table.
#[test]
fn fuzz_classify_seeds() {
    big_stack(|| {
        let langs = all_langs();
        for s in CLASSIFY_SEEDS {
            check_all(s, &langs);
        }
    });
}

/// The fuzz property on 20,000 fixed splices of the seeds (and a few raw
/// bytes), from a fixed-seed xorshift: a deterministic fuzz run.
#[test]
fn fuzz_classify_splices() {
    big_stack(|| {
        let langs = all_langs();
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        const BYTES: &[u8] = b"'\"`/*#\\\n\r{}$<>()[]=-x1 \xff";
        for _ in 0..20_000 {
            let mut src = Vec::new();
            for _ in 0..1 + next() % 6 {
                if next() % 4 == 0 {
                    src.push(BYTES[(next() % BYTES.len() as u64) as usize]);
                } else {
                    let s = CLASSIFY_SEEDS[(next() % CLASSIFY_SEEDS.len() as u64) as usize];
                    // a seed, or a random cut of it
                    let (a, b) = if s.is_empty() || next() % 2 == 0 {
                        (0, s.len())
                    } else {
                        let a = (next() % s.len() as u64) as usize;
                        (a, a + 1 + (next() % (s.len() - a) as u64) as usize)
                    };
                    src.extend_from_slice(&s[a..b]);
                }
            }
            check_all(&src, &langs);
        }
    });
}
