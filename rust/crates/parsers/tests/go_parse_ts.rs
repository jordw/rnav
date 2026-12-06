//! Ports of internal/codeindex/ondemand/parse_ts_test.go: the TypeScript /
//! TSX parser's raw result (ts::parse_ts, ts::parse_tsx), rendered as
//! "type name Lstart-end" lines as Go's checkTSSyms does. The case tables
//! are carried over verbatim; the inputs Go builds in code (strings.Repeat,
//! the JSX-budget file) are rebuilt here.

mod go_common;

use go_common::{assert_syms, on_parse_stack, s, time_limit};
use parsers::ts::{parse_ts, parse_tsx, TSResult};
use std::time::{Duration, Instant};

/// tsSymLines: "type name Lstart-end" per symbol.
fn ts_sym_lines(r: &TSResult) -> Vec<String> {
    r.symbols.iter().map(|x| format!("{} {} L{}-{}", x.typ, s(&x.name), x.start_line, x.end_line)).collect()
}

/// checkTSSyms, collecting every mismatch (Go's t.Errorf keeps going) and
/// failing once at the end.
#[derive(Default)]
struct Checks(Vec<String>);

impl Checks {
    fn check(&mut self, name: &str, r: TSResult, want: &[&str]) {
        let got = ts_sym_lines(&r);
        if got != want {
            self.0.push(format!("{name}:\n got: {got:?}\nwant: {want:?}"));
        }
    }

    /// Both modes on one source, named "<name> (ts)" / "<name> (tsx)".
    fn both(&mut self, name: &str, src: &str, want: &[&str]) {
        self.check(&format!("{name} (ts)"), parse_ts(src.as_bytes()), want);
        self.check(&format!("{name} (tsx)"), parse_tsx(src.as_bytes()), want);
    }

    fn finish(self) {
        assert!(self.0.is_empty(), "{} mismatches:\n{}", self.0.len(), self.0.join("\n"));
    }
}

type Cases<'a> = &'a [(&'a str, &'a str, &'a [&'a str])];

/// TestParseTS_Fixture: imports, exports, classes with accessors and private
/// fields, templates, regexes vs division, nested functions that must not
/// leak, export default / abstract / const enum.
#[test]
fn parse_ts_fixture() {
    let src = concat!(
        "// tricky.ts\n",
        "import fs from 'fs';\n",
        "import { readFile, writeFile as wf } from 'node:fs/promises';\n",
        "import * as path from 'path';\n",
        "import type { Config } from './config';\n",
        "import './polyfill';\n",
        "\n",
        "export const VERSION = \"1.0.0\";\n",
        "\n",
        "export function parse<T>(input: string): T {\n",
        "  return JSON.parse(input) as T;\n",
        "}\n",
        "\n",
        "export async function* stream(url: string) {\n",
        "  yield await fetch(url);\n",
        "}\n",
        "\n",
        "export class Widget<T extends Base> extends Component implements IWidget {\n",
        "  static readonly DEFAULT = 42;\n",
        "  #count: number = 0;\n",
        "\n",
        "  constructor(public name: string, private items: T[]) {\n",
        "    super();\n",
        "  }\n",
        "\n",
        "  get size(): number {\n",
        "    return this.items.length;\n",
        "  }\n",
        "\n",
        "  set size(n: number) {\n",
        "    this.items.length = n;\n",
        "  }\n",
        "\n",
        "  async render(opts: { x: number, y: number }): Promise<string> {\n",
        "    const header = `<<class Fake>>`;\n",
        "    const body = `template ${this.items.map(i => `item:${i}`).join(\", \")}`;\n",
        "    const re = /\\/class\\s+\\w+\\//g;\n",
        "    const r2 = this.size / 2 / 1;\n",
        "    if (r2 > 0) {\n",
        "      return header + body;\n",
        "    }\n",
        "    return \"\";\n",
        "  }\n",
        "\n",
        "  private validate(x: number): boolean {\n",
        "    return x / 2 > 0;\n",
        "  }\n",
        "}\n",
        "\n",
        "export interface IWidget {\n",
        "  render(opts: any): Promise<string>;\n",
        "}\n",
        "\n",
        "export type WidgetOpts = {\n",
        "  name: string;\n",
        "  items: unknown[];\n",
        "};\n",
        "\n",
        "export enum Status {\n",
        "  Idle = \"idle\",\n",
        "  Active = \"active\",\n",
        "}\n",
        "\n",
        "export namespace Util {\n",
        "  export function noop() {}\n",
        "}\n",
        "\n",
        "const inner = () => {\n",
        "  function nestedShouldNotLeak() {}\n",
        "};\n",
        "\n",
        // export default class — the 'default' keyword is skipped and the
        // class is recorded under its declared name.
        "export default class DefaultWidget {\n",
        "  greet(): string { return 'hi'; }\n",
        "}\n",
        "\n",
        // abstract class + abstract method — 'abstract' is treated as a
        // modifier and stripped; both the class and its abstract method
        // are recorded normally.
        "abstract class AbstractBase {\n",
        "  abstract doWork(): void;\n",
        "}\n",
        "\n",
        // const enum — the 'const' modifier before 'enum' is stripped and
        // the enum is recorded under its name like a regular enum.
        "const enum Direction { Up, Down }\n",
    );
    let r = parse_ts(src.as_bytes());
    let want: &[(&str, &str)] = &[
        ("const", "VERSION"),
        ("function", "parse"),
        ("function", "stream"),
        ("class", "Widget"),
        ("method", "constructor"),
        ("method", "size"),
        ("method", "size"),
        ("method", "render"),
        ("method", "validate"),
        ("interface", "IWidget"),
        ("type", "WidgetOpts"),
        ("enum", "Status"),
        ("namespace", "Util"),
        ("function", "noop"),
        ("const", "inner"),
        // export default class: recorded with its declared name.
        ("class", "DefaultWidget"),
        ("method", "greet"),
        // abstract class: 'abstract' is a modifier.
        ("class", "AbstractBase"),
        // abstract method: a regular method.
        ("method", "doWork"),
        // const enum: recorded as enum.
        ("enum", "Direction"),
    ];
    assert_syms(r.symbols.iter().map(|x| (x.typ, &x.name[..])), want);
    for x in &r.symbols {
        let n = s(&x.name);
        assert!(!["nestedShouldNotLeak", "Fake", "DEFAULT"].contains(&n.as_str()), "spurious symbol {} {n}", x.typ);
    }
    let paths: Vec<String> = r.imports.iter().map(|i| s(&i.path)).collect();
    assert_eq!(paths, ["fs", "node:fs/promises", "path", "./config", "./polyfill"]);
}

/// TestParseTS_OverloadSignaturesHaveValidSpan: overload signatures (no
/// body) end on their start line, never at 0 or before their start.
#[test]
fn parse_ts_overload_signatures_have_valid_span() {
    let src = concat!(
        "export function foo(x: number): number;\n",
        "export function foo(x: string): string;\n",
        "export function bar<T>(arr: Array<T>): Array<T>;\n",
        "export function foo(x: any): any { return x; }\n",
    );
    let r = parse_ts(src.as_bytes());
    for x in &r.symbols {
        assert!(x.end_line != 0, "symbol {} has EndLine=0; want >= StartLine ({})", s(&x.name), x.start_line);
        assert!(
            x.end_line >= x.start_line,
            "symbol {} has EndLine={} < StartLine={}",
            s(&x.name),
            x.end_line,
            x.start_line
        );
    }
}

/// TestParseTSX_JSXDoesNotDesync: JSX text and closing tags are not scanned
/// as strings or regexes; the declaration after each case survives.
#[test]
fn parse_tsx_jsx_does_not_desync() {
    let cases: Cases = &[
		("closing tag", "function A() { return <p>x</p>; }\nexport function After() {}\n",
			&["function A L1-1", "function After L2-2"]),
		("issue example", r#"export function Header() {
  return <p>Don't panic</p>;
}
export const Menu = () => { return <ul>{items.map(i => <li key={i}>{i}</li>)}</ul>; };
export function Footer() { return null; }
"#, &["function Header L1-3", "const Menu L4-4", "function Footer L5-5"]),
		("quotes in text", "const A = () => <p>\"quoted\" and it's {x}</p>;\nfunction After() {}\n",
			&["const A L1-1", "function After L2-2"]),
		("nested and attributes", r#"function A() {
  return (
    <div className="a'b" data-x='c"d' onClick={() => { if (x) { go("}"); } }} {...rest}>
      <Foo.Bar render={(y) => { return <span>{y}</span>; }} disabled />
      <my-el aria-label="}" svg:x={1} />
    </div>
  );
}
class After {
  m() {}
}
"#, &["function A L1-8", "class After L9-11", "method m L10-10"]),
		("fragment and self-closing", "const F = () => <><br/><img src=\"a\" /></>;\nfunction After() {}\n",
			&["const F L1-1", "function After L2-2"]),
		("cond and", "function A() { return <div>{cond && <X/>}{list.length > 0 && <Y>}</Y>}</div>; }\nfunction After() {}\n",
			&["function A L1-1", "function After L2-2"]),
		("ternary with less-than", "function A() { return <div>{a < b ? <A/> : <B/>}</div>; }\nfunction After() {}\n",
			&["function A L1-1", "function After L2-2"]),
		("multi-line", concat!(
r#"export function Card() {
  return (
    <section>
      <h1>
        Title: {title}
      </h1>
      {/* a comment with } and ' */}
      {items.map((it) => (
        <Item
          key={it.id}
          label={"#,
"`item ${it.name}`",
r#"}
        />
      ))}
    </section>
  );
}

export function After() {
  return null;
}
"#,
), &["function Card L1-16", "function After L18-20"]),
		("memo dedupe", "export const Panel = memo(function Panel() {\n  return <div/>;\n});\nexport function After() {}\n",
			&["function Panel L1-3", "function After L4-4"]),
		("class field initializer", "class C { renderX = () => (<p>Don't</p>); render() {} }\nexport function After() {}\n",
			&["class C L1-1", "method render L1-1", "function After L2-2"]),
		("multi-line class field", "class C {\n  renderX = () => {\n    return <p>it's {a}</p>;\n  };\n  render() {}\n}\nexport function After() {}\n",
			&["class C L1-6", "method render L5-5", "function After L7-7"]),
		("comments in tag", "const A = () => <div /* c's */ title=\"x\" // it's\n  id=\"y\">it's</div>;\nexport function After() {}\n",
			&["const A L1-1", "function After L3-3"]),
		("distinct function expression name kept", "const handler = wrap(function inner() {});\nfunction After() {}\n",
			&["const handler L1-1", "function inner L1-1", "function After L2-2"]),
		("unclosed element falls back", "const a = <div>\nfunction After() {}\n",
			&["const a L1-1", "function After L2-2"]),
    ];
    let mut c = Checks::default();
    for (name, src, want) in cases {
        c.check(name, parse_tsx(src.as_bytes()), want);
    }
    c.finish();
}

/// TestParseTSX_NonJSXAngles: '<' and '/' outside JSX parse as before in
/// both modes (generic arrows, type parameters, division).
#[test]
fn parse_tsx_non_jsx_angles() {
    let cases: Cases = &[
        ("generic fn type", "type F = <T>() => void;\nfunction After() {}\n", &["type F L1-1", "function After L2-2"]),
        (
            "generic arrow comma",
            "const f = <T,>(x: T) => x;\nfunction After() {}\n",
            &["const f L1-1", "function After L2-2"],
        ),
        (
            "generic arrow extends",
            "const f = <T extends object>(x: T) => { return x; };\nfunction After() {}\n",
            &["const f L1-1", "function After L2-2"],
        ),
        ("comparisons", "const ok = a < b && c > d;\nfunction After() {}\n", &["const ok L1-1", "function After L2-2"]),
        (
            "regex and division",
            "const r = /ab+c/g; const s = x / 2;\nfunction After() { return /[/}]/.test(s); }\n",
            &["const r L1-1", "const s L1-1", "function After L2-2"],
        ),
        ("chained division", "const n = a / b / c;\nfunction After() {}\n", &["const n L1-1", "function After L2-2"]),
    ];
    let mut c = Checks::default();
    for (name, src, want) in cases {
        c.check(&format!("{name} (tsx)"), parse_tsx(src.as_bytes()), want);
        c.check(&format!("{name} (ts)"), parse_ts(src.as_bytes()), want);
    }
    c.finish();
}

/// TestParseTS_AngleCastsNotJSX: plain TS mode keeps `<T>x` assertions out
/// of JSX handling.
#[test]
fn parse_ts_angle_casts_not_jsx() {
    let src = concat!(
        "function A() { const v = <Foo>bar; const w = <any>{ x: 1 }; return v; }\n",
        "function B() { return <string>baz; }\n",
        "function After() {}\n",
    );
    let mut c = Checks::default();
    c.check("casts", parse_ts(src.as_bytes()), &["function A L1-1", "function B L2-2", "function After L3-3"]);
    c.finish();
}

/// TestParseTS_RegexDoesNotCrossNewline: a '/' in regex position with no
/// closing '/' on its line is division.
#[test]
fn parse_ts_regex_does_not_cross_newline() {
    let src = concat!(
        "const total = sum\n",
        "  / count\n",
        "function A() {\n",
        "  return 1\n",
        "}\n",
        "const half = n / 2\n",
        "const re = /[{]/g\n",
        "function B() {}\n",
    );
    let want = ["const total L1-1", "function A L3-5", "const half L6-6", "const re L7-7", "function B L8-8"];
    let mut c = Checks::default();
    c.check("ts", parse_ts(src.as_bytes()), &want);
    c.check("tsx", parse_tsx(src.as_bytes()), &want);
    c.finish();
}

/// TestParseTS_RegexAfterFailedProbeOnLine: a failed regex probe inside an
/// unclosed '[' does not hide a later regex on its line; also a regex in a
/// class field initializer.
#[test]
fn parse_ts_regex_after_failed_probe_on_line() {
    let mut c = Checks::default();
    let src = concat!(
        "function A(total, arr, s) {\n",
        "  const v = total\n",
        "    / arr[s.search(/'/g)]\n",
        "  return v\n",
        "}\n",
        "function After() {}\n",
    );
    let want = ["function A L1-5", "function After L6-6"];
    c.check("ts", parse_ts(src.as_bytes()), &want);
    c.check("tsx", parse_tsx(src.as_bytes()), &want);

    // The mismatched element is not taken as JSX, so `</b>` reaches the
    // regex probe, which fails inside `[`.
    let jsx = concat!(
        "function A(a, s) {\n",
        "  return <a r={1}>x</b>{a[s.replace(/'/g, \"\")]};\n",
        "}\n",
        "export function After() {}\n",
    );
    c.check("mismatched element", parse_tsx(jsx.as_bytes()), &["function A L1-3", "function After L4-4"]);

    let field = "class C { static re = /[<{]/g; m() {} }\nexport function After() {}\n";
    let want = ["class C L1-1", "method m L1-1", "function After L2-2"];
    c.check("class field regex (ts)", parse_ts(field.as_bytes()), &want);
    c.check("class field regex (tsx)", parse_tsx(field.as_bytes()), &want);
    c.finish();
}

/// TestParseTSX_ProbesStayLinear: failed JSX / regex / pattern / type
/// probes stay linear. Go allows 2 s per input (both modes); so does a
/// release build here, a debug build 10 s.
#[test]
fn parse_tsx_probes_stay_linear() {
    let inputs: Vec<(&'static str, String)> = vec![
        ("unclosed elements", "x = <a>{y}{z}\n".repeat(30000)),
        ("unclosed classes", "/[".repeat(200000)),
        ("bare element paren", "x = <b>(y)\n".repeat(30000)),
        ("mismatched tags", "x = <a>{<b>}</a>\n".repeat(30000)),
        ("unclosed type args", "x = <A<B\n".repeat(30000)),
        ("template elements", "x = `${<a>{`\n".repeat(30000)),
        ("parameter elements", format!("class C {{\n{}}}\n", "  m(a = <a>{y}) {}\n".repeat(30000))),
        // Unbalanced parameters must not swallow the class's '}'.
        ("unbalanced parameters", "class C { m(a = /[/) {} }\n".repeat(30000)),
        // Each failed pattern or type annotation rescans what it covered.
        ("unclosed pattern defaults", "const [a = (\n".repeat(30000)),
        ("unclosed type annotations", "let a: A<(\n".repeat(30000)),
        ("unclosed decorators", format!("class C {{\n{}", "  @a(<b>{ m() {}\n".repeat(30000))),
        ("unclosed decorators, balanced members", format!("class C {{\n{}}}\n", "  @a( m() {}\n".repeat(30000))),
        // Blank and comment lines inside a type or a declaration list are
        // looked past once, not once per line.
        ("blank lines in a type", format!("declare const x: A{}| B\n", "\n".repeat(200000))),
        ("comment lines in a type", format!("let x: A\n{}& B = 1\n", "//x\n".repeat(100000))),
        ("blank lines in a list", format!("var a = 1{}, b = 2\n", "\n".repeat(200000))),
        ("comment lines in a list", format!("var a = 1\n{}, b = 2\n", "//x\n".repeat(100000))),
        ("unclosed type arguments", "var a = b < c, d = e < f\n".repeat(30000)),
        ("type arguments in one list", format!("var a = 1{}\n", ", b = c < d".repeat(50000))),
        ("nested unclosed type args", format!("var a = {}\n", "b<".repeat(100000))),
    ];
    let limit = time_limit(Duration::from_secs(2));
    // On rnav's parser stack: "template elements" nests `${` 30000 deep.
    let slow = on_parse_stack(move || {
        let mut slow = Vec::new();
        for (name, src) in &inputs {
            let start = Instant::now();
            parse_tsx(src.as_bytes());
            parse_ts(src.as_bytes());
            let d = start.elapsed();
            if d > limit {
                slow.push(format!("{name} ({} bytes): took {d:?}, want linear (limit {limit:?})", src.len()));
            }
        }
        slow
    });
    assert!(slow.is_empty(), "{}", slow.join("\n"));
}

/// TestParseTSX_RegexAfterJSXBudget: once failed JSX probes exhaust their
/// budget, later regexes are still recognised.
#[test]
fn parse_tsx_regex_after_jsx_budget() {
    let mut b = String::new();
    let mut want = Vec::new();
    let mut line = 1;
    for i in 0..6 {
        b.push_str(&format!("export const a{i} = <const T>(x: T) => x;\n"));
        want.push(format!("const a{i} L{line}-{line}"));
        line += 1;
    }
    b.push_str("const re = /it's {/;\n");
    want.push(format!("const re L{line}-{line}"));
    line += 1;
    for i in 0..200 {
        b.push_str(&format!("function f{i}() {{\n  return {i}\n}}\n"));
        want.push(format!("function f{i} L{line}-{}", line + 2));
        line += 3;
    }
    let want: Vec<&str> = want.iter().map(String::as_str).collect();
    let mut c = Checks::default();
    c.check("budget", parse_tsx(b.as_bytes()), &want);
    c.finish();
}

/// TestParseTS_FunctionExpressionNamedLikeVar: a function expression named
/// like its variable is one symbol; a same-named function in a later
/// statement stays separate.
#[test]
fn parse_ts_function_expression_named_like_var() {
    let cases: Cases = &[
        (
            "direct initializer",
            "var isArray = function isArray(x) {\n  return x\n}\nfunction After() {}\n",
            &["function isArray L1-3", "function After L4-4"],
        ),
        (
            "ASI assignment later",
            "let handler = null\nfunction setup() {\n  return 1\n}\nhandler = function handler(e) {\n  return e\n}\n",
            &["let handler L1-1", "function setup L2-4", "function handler L5-7"],
        ),
        (
            "ASI if block",
            "var fetchImpl = globalThis.fetch\nif (!fetchImpl) {\n  function fetchImpl() {}\n}\nfunction After() {}\n",
            &["var fetchImpl L1-1", "function fetchImpl L3-3", "function After L5-5"],
        ),
        ("comma ends declarator", "var a = 1, b = function a() {}\n", &["var a L1-1", "var b L1-1", "function a L1-1"]),
        (
            "later declarator",
            "var a = 1, isArray = function isArray(x) {\n  return x\n}\nfunction After() {}\n",
            &["var a L1-1", "function isArray L1-3", "function After L4-4"],
        ),
        ("object literal not merged", "const o = { f: function o() {} }\n", &["const o L1-1", "function o L1-1"]),
    ];
    let mut c = Checks::default();
    for (name, src, want) in cases {
        c.check(name, parse_tsx(src.as_bytes()), want);
        c.check(&format!("{name} (ts)"), parse_ts(src.as_bytes()), want);
    }
    c.finish();
}

/// TestParseTSX_ClosedGaps: generic elements, elements in parameter
/// defaults and template ${}, bare `<b>(`, closing tags matched.
#[test]
fn parse_tsx_closed_gaps() {
    let cases: Cases = &[
        (
            "generic element",
            "function A() { return <Table<Row> rows={r}>it's</Table>; }\nfunction After() {}\n",
            &["function A L1-1", "function After L2-2"],
        ),
        (
            "generic self-closing",
            "const t = <Table<Row> title=\"C:\\\" />;\nfunction After() {}\n",
            &["const t L1-1", "function After L2-2"],
        ),
        (
            "generic element, arrow type arg",
            "const t = <List<(x: A) => B> f={g}>it's</List>;\nfunction After() {}\n",
            &["const t L1-1", "function After L2-2"],
        ),
        (
            "method parameter default",
            "class C {\n  render(el = <p>it's</p>) {\n    return el\n  }\n  after() {}\n}\nfunction After() {}\n",
            &["class C L1-6", "method render L2-4", "method after L5-5", "function After L7-7"],
        ),
        (
            "template expression",
            "const s = `${<b>it's</b>}`;\nfunction After() {}\n",
            &["const s L1-1", "function After L2-2"],
        ),
        (
            "template in JSX expression",
            "const a = <p>{`${<b>it's</b>}`}</p>;\nfunction After() {}\n",
            &["const a L1-1", "function After L2-2"],
        ),
        (
            "bare element before paren",
            "function A() { return <b>(it's)</b>; }\nfunction After() {}\n",
            &["function A L1-1", "function After L2-2"],
        ),
        (
            "mismatched closing tag",
            "const a = x => <a>\nfunction Mid() { return 1 }\nconst s = \"</b>\"\nfunction After() {}\n",
            &["const a L1-1", "function Mid L2-2", "const s L3-3", "function After L4-4"],
        ),
        (
            "names and spaces still match",
            "const a = <Foo.Bar><svg:x><my-el>it's</ my-el ></svg:x></ Foo.Bar>;\nfunction After() {}\n",
            &["const a L1-1", "function After L2-2"],
        ),
        (
            "fragments match each other",
            "const a = <><>it's</></>;\nfunction After() {}\n",
            &["const a L1-1", "function After L2-2"],
        ),
    ];
    let mut c = Checks::default();
    for (name, src, want) in cases {
        c.check(name, parse_tsx(src.as_bytes()), want);
    }
    c.finish();
}

/// TestParseTSX_BareAngleTypePositions: a bare `<T>` followed by a
/// parameter list and '=>' or ':' stays a generic signature.
#[test]
fn parse_tsx_bare_angle_type_positions() {
    let cases: Cases = &[
        ("type alias", "type F = <T>() => void;\nfunction After() {}\n", &["type F L1-1", "function After L2-2"]),
        ("annotation", "let f: <T>(x: T) => T;\nfunction After() {}\n", &["let f L1-1", "function After L2-2"]),
        (
            "interface member",
            "interface I { m: <T>() => void }\nfunction After() {}\n",
            &["interface I L1-1", "function After L2-2"],
        ),
        (
            "call signature",
            "type C = { <T>(x: T): T };\nfunction After() {}\n",
            &["type C L1-1", "function After L2-2"],
        ),
        (
            "generic arrow comma",
            "const f = <T,>(x: T) => x;\nfunction After() {}\n",
            &["const f L1-1", "function After L2-2"],
        ),
    ];
    let mut c = Checks::default();
    for (name, src, want) in cases {
        c.check(&format!("{name} (tsx)"), parse_tsx(src.as_bytes()), want);
        c.check(&format!("{name} (ts)"), parse_ts(src.as_bytes()), want);
    }
    c.finish();
}

/// TestParseTS_SignaturesSkipStringsAndRegexes: parameter lists, return
/// types and template ${} skip strings and same-line regexes whole.
#[test]
fn parse_ts_signatures_skip_strings_and_regexes() {
    let cases: Cases = &[
        (
            "regex in parameter default",
            "class C {\n  m(re = /[(']/) {}\n  n() {}\n}\nfunction After() {}\n",
            &["class C L1-4", "method m L2-2", "method n L3-3", "function After L5-5"],
        ),
        (
            "string in return type",
            "class C {\n  m(): '{' | '}' { return '{' }\n  n() {}\n}\nfunction After() {}\n",
            &["class C L1-4", "method m L2-2", "method n L3-3", "function After L5-5"],
        ),
        (
            "regex in template expression",
            "const s = `${t.replace(/'/g, \"\")}`;\nfunction After() {}\n",
            &["const s L1-1", "function After L2-2"],
        ),
        // Stray brackets are stepped over as SkipBalanced did; a stray
        // '}' is left to close the class.
        (
            "stray paren in interface",
            "interface I { a(): void) }\nfunction After() {}\n",
            &["interface I L1-1", "function After L2-2"],
        ),
        (
            "stray bracket in parameters",
            "class C {\n  m(a]) {\n  }\n  n() {}\n}\nfunction After() {}\n",
            &["class C L1-5", "method m L2-3", "method n L4-4", "function After L6-6"],
        ),
        (
            "unbalanced parameters",
            "class C { m(a = /[/) {} }\nfunction After() {}\n",
            &["class C L1-1", "method m L1-1", "function After L2-2"],
        ),
    ];
    let mut c = Checks::default();
    for (name, src, want) in cases {
        c.check(&format!("{name} (tsx)"), parse_tsx(src.as_bytes()), want);
        c.check(&format!("{name} (ts)"), parse_ts(src.as_bytes()), want);
    }
    c.finish();
}

/// TestParseTS_ModifierNamedMembers: a modifier keyword followed by '(' or
/// '<' is a method's name, by '=' or ':' a field's.
#[test]
fn parse_ts_modifier_named_members() {
    let src = concat!(
        "class C {\n",
        "  get() { return 1 }\n",
        "  set(v) {}\n",
        "  static() {}\n",
        "  async() {}\n",
        "  get<T>(k: T) {}\n",
        "  static = 1;\n",
        "  async: boolean\n",
        "  get value() { return 1 }\n",
        "  set value(v) {}\n",
        "  static async foo() {}\n",
        "  async *gen() {}\n",
        "  *gen2() {}\n",
        "  static {\n",
        "  }\n",
        "}\n",
        "function After() {}\n",
    );
    let want = [
        "class C L1-16",
        "method get L2-2",
        "method set L3-3",
        "method static L4-4",
        "method async L5-5",
        "method get L6-6",
        "method value L9-9",
        "method value L10-10",
        "method foo L11-11",
        "method gen L12-12",
        "method gen2 L13-13",
        "function After L17-17",
    ];
    let mut c = Checks::default();
    c.check("ts", parse_ts(src.as_bytes()), &want);
    c.check("tsx", parse_tsx(src.as_bytes()), &want);
    c.finish();
}

/// TestParseTS_GeneratorStar: '*' starts a generator method only after
/// ';', '{', '}' or a modifier.
#[test]
fn parse_ts_generator_star() {
    let cases: Cases = &[
		("multiplication continues field", "export class Store {\n  total = this.price\n    * qty(this.count);\n  add(item: Item) {\n    this.items.push(item);\n  }\n}\n",
			&["class Store L1-7", "method add L4-6"]),
		("after brace, semicolon and method", "class C {\n  *a() {}\n  x = 1;\n  *b() {}\n  m() {}\n  *c() {}\n}\nfunction After() {}\n",
			&["class C L1-7", "method a L2-2", "method b L4-4", "method m L5-5", "method c L6-6", "function After L8-8"]),
		("after modifiers and comments", "class C {\n  async *a() {}\n  static /* c */ *b() {}\n  x = 1; // c\n  *d() {}\n  private async\n  *e() {}\n}\n",
			&["class C L1-8", "method a L2-2", "method b L3-3", "method d L5-5", "method e L7-7"]),
		("same line", "class C { *a() {} *b() {} }\n",
			&["class C L1-1", "method a L1-1", "method b L1-1"]),
    ];
    let mut c = Checks::default();
    for (name, src, want) in cases {
        c.both(name, src, want);
    }
    c.finish();
}

/// TestParseTS_Destructuring: destructuring declarations record every bound
/// name; declaration lists every declarator; locals and for heads nothing.
#[test]
fn parse_ts_destructuring() {
    let cases: Cases = &[
		("object and array",
			"export const { actions, reducer } = createSlice({ name: 'x' });\nexport const [first, second] = pair;\nfunction after() {}\n",
			&["const actions L1-1", "const reducer L1-1", "const first L2-2", "const second L2-2", "function after L3-3"]),
		("renames, defaults, computed and quoted keys",
			concat!(
"const { a: b, c = 1, d: e = f({ x: '}' }), g = () => { return 1 }, h = `${'}'}`, i = /}/ } = obj;\n",
"let { [k]: v, 'str-key': s, 0: z, [`${a}`]: w } = obj;\nvar after = 1;\n",
),
			&["const b L1-1", "const c L1-1", "const e L1-1", "const g L1-1", "const h L1-1", "const i L1-1",
				"let v L2-2", "let s L2-2", "let z L2-2", "let w L2-2", "var after L3-3"]),
		("nested, rest and holes",
			"const { a: { b, c }, d: [e, f], ...rest } = x;\nconst [, second, , fourth = 4, ...others] = arr;\nconst [[n1, n2], { m }] = nested;\nfunction after() {}\n",
			&["const b L1-1", "const c L1-1", "const e L1-1", "const f L1-1", "const rest L1-1",
				"const second L2-2", "const fourth L2-2", "const others L2-2",
				"const n1 L3-3", "const n2 L3-3", "const m L3-3", "function after L4-4"]),
		("multi-line and typed",
			concat!(
"export const {\n  alpha,\n  beta: {\n    gamma, // c\n  },\n}: Config = load();\n",
"const { a }: { a: string, b: number } = x, b = 2;\nconst c: Map<string, number> = new Map(), d = 3;\nexport class After {}\n",
),
			&["const alpha L1-6", "const gamma L1-6", "const a L7-7", "const b L7-7", "const c L8-8", "const d L8-8",
				"class After L9-9"]),
		("declaration lists",
			concat!(
"var x = 1, y = function () { var inner, also; }, z;\nlet p = f(a, b), q = [1, 2], r = { s: 1, t: 2 };\n",
"var u = require('u')\n  , w = require('w');\nvar m = 1,\n  n = 2\nconst after = g(1, 2)\nh(3, 4), k = 5\n",
),
			&["var x L1-1", "var y L1-1", "var z L1-1", "let p L2-2", "let q L2-2", "let r L2-2",
				"var u L3-3", "var w L4-4", "var m L5-5", "var n L6-6", "const after L7-7"]),
		("generic arrows are not declarators",
			"const fn = <T,>(a: T) => a, g = <T, U>(a: T, b: U) => a, after = 1;\nfunction last() {}\n",
			&["const fn L1-1", "const g L1-1", "const after L1-1", "function last L2-2"]),
		("locals and for heads record nothing",
			"function f(xs) {\n  for (const { a, b } of xs) {}\n  const { c } = xs;\n  let [d] = xs;\n}\nfor (const { e } of ys) {}\nconst after = 1;\n",
			&["function f L1-5", "const after L7-7"]),
		("no dedupe with a function expression",
			"const { P } = x, Q = memo(function P() {\n});\nconst R = memo(function R() {\n});\n",
			&["const P L1-1", "const Q L1-1", "function P L1-2", "function R L3-4"]),
		("not a pattern",
			"const { a.b } = x;\nconst [a + 1] = y;\nfunction after() {}\n",
			&["function after L3-3"]),
		("namespace",
			"namespace N {\n  export const { a } = x, [b] = y;\n}\nfunction after() {}\n",
			&["namespace N L1-3", "const a L2-2", "const b L2-2", "function after L4-4"]),
		("commas in type arguments and parameters are not declarators",
			concat!(
"export const fetchUser = createAsyncThunk<User, number, { state: RootState }>('u', async () => 1);\n",
"const x = foo<A, B, C>(), y = 1;\nlet v = new Foo<A, B,\n  C>()\nconst z = w as unknown as Foo<A, B, C>;\n",
"const fn = <A, B, C>(a: A) => a;\nconst f = <T = A, U = B>() => 1;\nconst g = <T, U,>(a: T) => a, h = 2;\n",
"const nested = m<Map<A, B>, C>(), k = 3;\nconst lt = a < b, c = d;\nfunction after() {}\n",
),
			&["const fetchUser L1-1", "const x L2-2", "const y L2-2", "let v L3-3", "const z L5-5", "const fn L6-6",
				"const f L7-7", "const g L8-8", "const h L8-8", "const nested L9-9", "const k L9-9",
				"const lt L10-10", "const c L10-10", "function after L11-11"]),
		("comparisons do not open type lists",
			"const a = x < y, b = 2, c = d >= e;\nconst m = new Map<A, Map<B, C>>(), n = 1;\nconst f = <\n  T,\n  U,\n>(a: T) => a, g = 1;\nfunction after() {}\n",
			&["const a L1-1", "const b L1-1", "const c L1-1", "const m L2-2", "const n L2-2",
				"const f L3-3", "const g L6-6", "function after L7-7"]),
		("import expressions do not end the list",
			"const a = import('x'), b = 1, m = import.meta.url, n = 2;\nfunction after() {}\n",
			&["const a L1-1", "const b L1-1", "const m L1-1", "const n L1-1", "function after L2-2"]),
		("object type after an overload",
			"export declare function f(a?: string): boolean;\ndeclare const K: {\n  readonly a: { b: 1 };\n};\nexport type T = {\n  [k in X]: true;\n};\nfunction after() {}\n",
			&["function f L1-1", "const K L2-2", "type T L5-5", "function after L8-8"]),
    ];
    let mut c = Checks::default();
    for (name, src, want) in cases {
        c.both(name, src, want);
    }
    // The one case Go builds with strings.Repeat.
    let src = format!(
        "var a = 1, b = x{}\nconst [d] = e, p = 1, q = f<A>(), r = 2;\nclass C {{\n  @HostListener(\"click\") onClick() {{}}\n}}\n",
        " < y".repeat(3000)
    );
    let want = [
        "var a L1-1",
        "var b L1-1",
        "const d L2-2",
        "const p L2-2",
        "const q L2-2",
        "const r L2-2",
        "class C L3-5",
        "method onClick L4-4",
    ];
    c.both("a line of comparisons spends no budget", &src, &want);
    c.finish();
}

/// TestParseTS_Decorators: decorators before a class or member are skipped
/// whole; a member on the same line or a generator after them is found.
#[test]
fn parse_ts_decorators() {
    let cases: Cases = &[
		("angular",
			concat!(
"@Component({ selector: 'app-x' })\nexport class XComponent {\n  @Input() name: string;\n",
"  @Output() changed = new EventEmitter<string>();\n  @HostListener('click', ['$event']) onClick(e: Event) {\n",
"    this.changed.emit(this.name);\n  }\n  @ViewChild('ref')\n  ref: ElementRef;\n  ngOnInit() {}\n}\nexport function after() {}\n",
),
			&["class XComponent L2-11", "method onClick L5-7", "method ngOnInit L10-10", "function after L12-12"]),
		("member forms",
			concat!(
"class C {\n",
"  @a.b.c m1() {}\n",
"  @dec<string>({ x: () => { return '}' } }) m2() {}\n",
"  @one @two() @three.x(`}`, [1, { y: /}/ }]) m3() {}\n",
"  @one\n",
"  @two()\n",
"  m4() {}\n",
"  @Input() private readonly x = 1;\n",
"  @Input() static async m5() {}\n",
"  @HostBinding('class') get cls() { return '' }\n",
"  @dec set val(v) {}\n",
"  @dec() *gen() {}\n",
"  total = 1\n",
"  @dec\n",
"  *gen2() {}\n",
"  constructor(@Inject(TOKEN) private x: X, @Optional() y?: Y) {}\n",
"  @(foo.bar()) m6() {}\n",
"  @dec() field: string\n",
"  @dec m7() {}\n",
"}\nfunction after() {}\n",
),
			&["class C L1-20", "method m1 L2-2", "method m2 L3-3", "method m3 L4-4", "method m4 L7-7",
				"method m5 L9-9", "method cls L10-10", "method val L11-11", "method gen L12-12", "method gen2 L15-15",
				"method constructor L16-16", "method m6 L17-17", "method m7 L19-19", "function after L21-21"]),
		("unclosed decorator arguments",
			"class C {\n  @dec(() => (x) m() {}\n  n() {}\n}\nfunction after() {}\n",
			&["class C L1-4", "method n L3-3", "function after L5-5"]),
		("top level",
			"@dec export class A {}\nexport @dec class B {}\n@dec() export default class C {}\n@a.b({ x: [1, 2] })\n@c\nexport abstract class D {\n  m() {}\n}\nfunction after() {}\n",
			&["class A L1-1", "class B L2-2", "class C L3-3", "class D L6-8", "method m L7-7", "function after L9-9"]),
    ];
    let mut c = Checks::default();
    for (name, src, want) in cases {
        c.both(name, src, want);
    }
    let jsx = concat!(
"@observer\nclass Comp extends React.Component {\n  @observable count = 0;\n  @action.bound inc() { this.count++ }\n",
"  render() { return <div onClick={this.inc}>@{this.count} a@b.c</div> }\n}\nfunction after() {}\n",
);
    c.check(
        "jsx",
        parse_tsx(jsx.as_bytes()),
        &["class Comp L2-6", "method inc L4-4", "method render L5-5", "function after L7-7"],
    );
    c.finish();
}
