//! The adversarial seed corpus through every parser, raw (a panic fails the
//! test) and through the recovering `parse` entry point, plus the
//! `safe_parse` backstop, and a fixed-seed mutation loop: 4000 mutants of
//! the seeds, each through every parser raw.
use parsers::types::{parse_lang_raw, safe_parse, Lang};
use parsers::{parse, SymbolInfo};

const LANGS: [Lang; 17] = [
    Lang::Go,
    Lang::Python,
    Lang::TS,
    Lang::TSX,
    Lang::Ruby,
    Lang::ERB,
    Lang::Java,
    Lang::Kotlin,
    Lang::Scala,
    Lang::Lua,
    Lang::Yaml,
    Lang::CSharp,
    Lang::Swift,
    Lang::Php,
    Lang::Cpp,
    Lang::Zig,
    Lang::Rust,
];

/// One file extension per parser, for the dispatch path.
const EXTS: [&str; 18] = [
    ".go", ".py", ".ts", ".rs", ".java", ".cs", ".cpp", ".kt", ".swift", ".php", ".scala", ".lua", ".zig", ".rb",
    ".js", ".tsx", ".yml", ".erb",
];

/// Unterminated tokens, lone delimiters, deep nesting,
/// raw-string and lifetime starts, truncated headers, non-UTF-8.
fn seeds() -> Vec<Vec<u8>> {
    let mut v: Vec<Vec<u8>> = [
        &b""[..],
        b" ",
        b"\n\n\n",
        b"\t\t",
        b"\"unterminated string",
        b"'",
        b"''",
        b"'a",
        b"/* unterminated block comment",
        b"//",
        b"#",
        b"--",
        b"`",
        b"``",
        b"fn f<'a>(x: &'a T",
        b"r#\"",
        b"R\"(",
        b"--[[ unterminated lua long comment",
        b"=begin\n",
        b"\"\"\"",
        b"'''",
        b"\\",
        b"\"\\",
        b"'\\",
        b"def f(\n",
        b"class C:\n    def m(self",
        b"func F() {",
        b"interface I<T extends",
        b"template<typename",
        b"\xff\xfe\x00\x01 \xc3\x28 garbage",
        b"package p\nfunc F() int { return 1 }\n",
        b"class A { def m = { x => x } }",
    ]
    .iter()
    .map(|s| s.to_vec())
    .collect();
    v.push(b"{".repeat(4000));
    v.push(b"(".repeat(4000));
    v.push(b"<".repeat(2000));
    v.push(b"[[".repeat(2000));
    v
}

/// Run on a tiny 512 KiB stack to prove the iterative parsers need O(1) stack.
fn on_parse_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(512 << 10).spawn(f).unwrap().join().unwrap();
}

/// 1 MiB of deeply nested template literals, JSX attributes, Ruby and Kotlin
/// string interpolations must parse on a 512 KiB stack without overflowing.
#[test]
fn deep_nesting_uses_constant_stack() {
    on_parse_stack(|| {
        let ts_tmpl = b"`${".repeat(350_000);
        parse_lang_raw(Lang::TS, &ts_tmpl);
        let tsx_attr = b"<a b={".repeat(175_000);
        parse_lang_raw(Lang::TSX, &tsx_attr);
        let rb_interp = b"\"#{".repeat(350_000);
        parse_lang_raw(Lang::Ruby, &rb_interp);
        let kt_interp = b"\"${".repeat(350_000);
        parse_lang_raw(Lang::Kotlin, &kt_interp);
    });
}

/// The seed corpus: every parser raw, so a panic fails.
#[test]
fn raw_parsers_no_panic_on_seeds() {
    on_parse_stack(|| {
        for s in seeds() {
            for l in LANGS {
                parse_lang_raw(l, &s);
            }
        }
    });
}

/// The seed corpus through the dispatch + recovery path.
#[test]
fn parse_no_panic_on_seeds() {
    on_parse_stack(|| {
        for s in seeds() {
            for e in EXTS {
                let _ = parse(&format!("seed{e}"), &s);
            }
        }
    });
}

/// A panicking parser degrades to no symbols;
/// a normal result passes through.
#[test]
fn safe_parse_recovers_panic() {
    let got = safe_parse(|| panic!("boom"));
    assert!(got.is_empty(), "safe_parse should return nothing on panic, got {got:?}");
    let ok = SymbolInfo {
        typ: "function",
        name: b"ok".to_vec(),
        start_line: 1,
        end_line: 1,
        start_byte: 0,
        end_byte: 1,
        parent_index: -1,
        receiver: Vec::new(),
    };
    let want = ok.clone();
    let got = safe_parse(move || vec![ok]);
    assert_eq!(got, vec![want]);
}

/// xorshift64*: a fixed sequence, so a failure reproduces.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Tokens worth splicing in: the delimiters the lexers special-case.
const TOKENS: [&[u8]; 24] = [
    b"\"",
    b"'",
    b"`",
    b"\"\"\"",
    b"/*",
    b"*/",
    b"//",
    b"#",
    b"--[[",
    b"]]",
    b"{",
    b"}",
    b"(",
    b")",
    b"<",
    b">",
    b"\\",
    b"\n",
    b"\r\n",
    b"r#\"",
    b"=begin\n",
    b"<<~EOS\n",
    b"\xff",
    b"\x00",
];

fn mutate(r: &mut Rng, corpus: &[Vec<u8>]) -> Vec<u8> {
    let mut d = corpus[r.below(corpus.len())].clone();
    for _ in 0..1 + r.below(4) {
        let at = r.below(d.len() + 1);
        match r.below(5) {
            0 if !d.is_empty() => {
                let end = (at + 1 + r.below(8)).min(d.len());
                d.drain(at.min(d.len())..end);
            }
            1 if at < d.len() => d[at] = r.next() as u8,
            2 => {
                let t = TOKENS[r.below(TOKENS.len())];
                d.splice(at..at, t.iter().copied());
            }
            _ => {
                let other = &corpus[r.below(corpus.len())];
                let a = r.below(other.len() + 1);
                let b = (a + r.below(64)).min(other.len());
                d.splice(at..at, other[a..b].iter().copied());
            }
        }
    }
    d
}

/// 4000 fixed-seed mutants of the seeds (and of
/// some real code), each through every parser raw.
#[test]
fn raw_parsers_no_panic_on_mutants() {
    on_parse_stack(|| {
        let mut corpus = seeds();
        corpus.extend(
            [
                &b"package p\n\ntype T struct{ A int }\n\nfunc (t *T) M(x int) (int, error) {\n\treturn `raw`, nil\n}\n"[..],
                b"class A:\n    \"\"\"doc\"\"\"\n    def m(self, x=\"{\"):\n        return f'{x}'\n",
                b"export class C<T> {\n  m(): void { const s = `a${b}c`; }\n}\nfunction f() {}\n",
                b"impl<'a> S<'a> {\n    fn f(&self) -> &'a str { r#\"x\"# }\n}\n",
                b"module M\n  class C\n    def m\n      <<~EOS\n        x\n      EOS\n    end\n  end\nend\n",
                b"namespace N { public class C { void M() { var s = @\"x\"\"y\"; } } }\n",
                b"key:\n  nested: |\n    text\n  other: [1, 2]\n",
                b"<% if x %><%= y %><% end %>\n",
                b"local function f() return [[x]] end\n",
                b"#define M(x) \\\n  do { x; } while (0)\ntemplate<class T> struct S { void f() {} };\n",
            ]
            .iter()
            .map(|s| s.to_vec()),
        );
        let mut r = Rng(0x9E37_79B9_7F4A_7C15);
        for i in 0..4000 {
            let d = mutate(&mut r, &corpus);
            for l in LANGS {
                let res = std::panic::catch_unwind(|| parse_lang_raw(l, &d));
                assert!(res.is_ok(), "mutant {i} panics the {l:?} parser: {:?}", String::from_utf8_lossy(&d));
            }
        }
    });
}
