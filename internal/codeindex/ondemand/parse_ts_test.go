package ondemand

import (
	"fmt"
	"strings"
	"testing"
	"time"
)

func TestParseTS_Fixture(t *testing.T) {
	src := []byte("// tricky.ts\n" +
		"import fs from 'fs';\n" +
		"import { readFile, writeFile as wf } from 'node:fs/promises';\n" +
		"import * as path from 'path';\n" +
		"import type { Config } from './config';\n" +
		"import './polyfill';\n" +
		"\n" +
		"export const VERSION = \"1.0.0\";\n" +
		"\n" +
		"export function parse<T>(input: string): T {\n" +
		"  return JSON.parse(input) as T;\n" +
		"}\n" +
		"\n" +
		"export async function* stream(url: string) {\n" +
		"  yield await fetch(url);\n" +
		"}\n" +
		"\n" +
		"export class Widget<T extends Base> extends Component implements IWidget {\n" +
		"  static readonly DEFAULT = 42;\n" +
		"  #count: number = 0;\n" +
		"\n" +
		"  constructor(public name: string, private items: T[]) {\n" +
		"    super();\n" +
		"  }\n" +
		"\n" +
		"  get size(): number {\n" +
		"    return this.items.length;\n" +
		"  }\n" +
		"\n" +
		"  set size(n: number) {\n" +
		"    this.items.length = n;\n" +
		"  }\n" +
		"\n" +
		"  async render(opts: { x: number, y: number }): Promise<string> {\n" +
		"    const header = `<<class Fake>>`;\n" +
		"    const body = `template ${this.items.map(i => `item:${i}`).join(\", \")}`;\n" +
		"    const re = /\\/class\\s+\\w+\\//g;\n" +
		"    const r2 = this.size / 2 / 1;\n" +
		"    if (r2 > 0) {\n" +
		"      return header + body;\n" +
		"    }\n" +
		"    return \"\";\n" +
		"  }\n" +
		"\n" +
		"  private validate(x: number): boolean {\n" +
		"    return x / 2 > 0;\n" +
		"  }\n" +
		"}\n" +
		"\n" +
		"export interface IWidget {\n" +
		"  render(opts: any): Promise<string>;\n" +
		"}\n" +
		"\n" +
		"export type WidgetOpts = {\n" +
		"  name: string;\n" +
		"  items: unknown[];\n" +
		"};\n" +
		"\n" +
		"export enum Status {\n" +
		"  Idle = \"idle\",\n" +
		"  Active = \"active\",\n" +
		"}\n" +
		"\n" +
		"export namespace Util {\n" +
		"  export function noop() {}\n" +
		"}\n" +
		"\n" +
		"const inner = () => {\n" +
		"  function nestedShouldNotLeak() {}\n" +
		"};\n" +
		"\n" +
		// export default class — the 'default' keyword is skipped and the
		// class is recorded under its declared name.
		"export default class DefaultWidget {\n" +
		"  greet(): string { return 'hi'; }\n" +
		"}\n" +
		"\n" +
		// abstract class + abstract method — 'abstract' is treated as a
		// modifier and stripped; both the class and its abstract method
		// are recorded normally.
		"abstract class AbstractBase {\n" +
		"  abstract doWork(): void;\n" +
		"}\n" +
		"\n" +
		// const enum — the 'const' modifier before 'enum' is stripped and
		// the enum is recorded under its name like a regular enum.
		"const enum Direction { Up, Down }\n")

	r := ParseTS(src)
	for i, s := range r.Symbols {
		t.Logf("[%d] %-9s %-20s L%d-%d parent=%d", i, s.Type, s.Name, s.StartLine, s.EndLine, s.Parent)
	}
	for i, imp := range r.Imports {
		t.Logf("imp[%d] %s (L%d)", i, imp.Path, imp.Line)
	}

	want := []struct{ typ, name string }{
		{"const", "VERSION"},
		{"function", "parse"},
		{"function", "stream"},
		{"class", "Widget"},
		{"method", "constructor"},
		{"method", "size"},
		{"method", "size"},
		{"method", "render"},
		{"method", "validate"},
		{"interface", "IWidget"},
		{"type", "WidgetOpts"},
		{"enum", "Status"},
		{"namespace", "Util"},
		{"function", "noop"},
		{"const", "inner"},
		// export default class: recorded with declared name, 'default' stripped.
		{"class", "DefaultWidget"},
		{"method", "greet"},
		// abstract class: 'abstract' treated as modifier, class recorded normally.
		{"class", "AbstractBase"},
		// abstract method: recorded as a regular method.
		{"method", "doWork"},
		// const enum: 'const' modifier stripped, recorded as enum.
		{"enum", "Direction"},
	}
	if len(r.Symbols) != len(want) {
		t.Errorf("got %d symbols, want %d", len(r.Symbols), len(want))
		for i, s := range r.Symbols {
			t.Logf("  [%d] %s %q", i, s.Type, s.Name)
		}
	}
	for i, w := range want {
		if i >= len(r.Symbols) {
			break
		}
		if r.Symbols[i].Type != w.typ || r.Symbols[i].Name != w.name {
			t.Errorf("symbol %d: got %s %q, want %s %q", i, r.Symbols[i].Type, r.Symbols[i].Name, w.typ, w.name)
		}
	}
	for _, s := range r.Symbols {
		if s.Name == "nestedShouldNotLeak" || s.Name == "Fake" || s.Name == "DEFAULT" {
			t.Errorf("spurious symbol: %+v", s)
		}
	}

	wantPaths := []string{"fs", "node:fs/promises", "path", "./config", "./polyfill"}
	if len(r.Imports) != len(wantPaths) {
		t.Errorf("got %d imports, want %d", len(r.Imports), len(wantPaths))
	}
	for i, wp := range wantPaths {
		if i >= len(r.Imports) {
			break
		}
		if r.Imports[i].Path != wp {
			t.Errorf("import %d: got %q want %q", i, r.Imports[i].Path, wp)
		}
	}
}

// TestParseTS_OverloadSignaturesHaveValidSpan guards against a
// regression where overloaded function signatures had EndLine left at
// 0 because no `{...}` body follows them. Downstream
// `ondemand.GetSymbol` filters such symbols via `hasValidSpan`, so
// rename of an overloaded function reported "symbol not found" on the
// reverse pass — see vscode-dispose finding in
// project_rename_bug_backlog_2026_05_02. parseFunction now defaults
// EndLine to startLine; for impls handleCloseBrace overwrites it.
func TestParseTS_OverloadSignaturesHaveValidSpan(t *testing.T) {
	src := []byte("export function foo(x: number): number;\n" +
		"export function foo(x: string): string;\n" +
		"export function bar<T>(arr: Array<T>): Array<T>;\n" +
		"export function foo(x: any): any { return x; }\n")
	r := ParseTS(src)
	for _, s := range r.Symbols {
		if s.EndLine == 0 {
			t.Errorf("symbol %q has EndLine=0; want >= StartLine (%d)", s.Name, s.StartLine)
		}
		if s.EndLine < s.StartLine {
			t.Errorf("symbol %q has EndLine=%d < StartLine=%d", s.Name, s.EndLine, s.StartLine)
		}
	}
}

// tsSymLines renders symbols as "type name Lstart-end" for comparison.
func tsSymLines(r TSResult) []string {
	out := make([]string, len(r.Symbols))
	for i, s := range r.Symbols {
		out[i] = fmt.Sprintf("%s %s L%d-%d", s.Type, s.Name, s.StartLine, s.EndLine)
	}
	return out
}

func checkTSSyms(t *testing.T, name string, r TSResult, want []string) {
	t.Helper()
	got := tsSymLines(r)
	if strings.Join(got, "\n") != strings.Join(want, "\n") {
		t.Errorf("%s:\n got: %q\nwant: %q", name, got, want)
	}
}

// TestParseTSX_JSXDoesNotDesync guards against JSX text and closing tags
// being scanned as strings or regexes: `</p>` reached the regex scanner,
// which ran across lines to the next '/', so later braces went uncounted
// and every following top-level declaration was dropped as nested. Each
// case ends with a declaration after the JSX that must survive.
func TestParseTSX_JSXDoesNotDesync(t *testing.T) {
	cases := []struct {
		name string
		src  string
		want []string
	}{
		{"closing tag", "function A() { return <p>x</p>; }\nexport function After() {}\n",
			[]string{"function A L1-1", "function After L2-2"}},
		{"issue example", `export function Header() {
  return <p>Don't panic</p>;
}
export const Menu = () => { return <ul>{items.map(i => <li key={i}>{i}</li>)}</ul>; };
export function Footer() { return null; }
`, []string{"function Header L1-3", "const Menu L4-4", "function Footer L5-5"}},
		{"quotes in text", "const A = () => <p>\"quoted\" and it's {x}</p>;\nfunction After() {}\n",
			[]string{"const A L1-1", "function After L2-2"}},
		{"nested and attributes", `function A() {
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
`, []string{"function A L1-8", "class After L9-11", "method m L10-10"}},
		{"fragment and self-closing", "const F = () => <><br/><img src=\"a\" /></>;\nfunction After() {}\n",
			[]string{"const F L1-1", "function After L2-2"}},
		{"cond and", "function A() { return <div>{cond && <X/>}{list.length > 0 && <Y>}</Y>}</div>; }\nfunction After() {}\n",
			[]string{"function A L1-1", "function After L2-2"}},
		{"ternary with less-than", "function A() { return <div>{a < b ? <A/> : <B/>}</div>; }\nfunction After() {}\n",
			[]string{"function A L1-1", "function After L2-2"}},
		{"multi-line", `export function Card() {
  return (
    <section>
      <h1>
        Title: {title}
      </h1>
      {/* a comment with } and ' */}
      {items.map((it) => (
        <Item
          key={it.id}
          label={` + "`item ${it.name}`" + `}
        />
      ))}
    </section>
  );
}

export function After() {
  return null;
}
`, []string{"function Card L1-16", "function After L18-20"}},
		{"memo dedupe", "export const Panel = memo(function Panel() {\n  return <div/>;\n});\nexport function After() {}\n",
			[]string{"function Panel L1-3", "function After L4-4"}},
		{"class field initializer", "class C { renderX = () => (<p>Don't</p>); render() {} }\nexport function After() {}\n",
			[]string{"class C L1-1", "method render L1-1", "function After L2-2"}},
		{"multi-line class field", "class C {\n  renderX = () => {\n    return <p>it's {a}</p>;\n  };\n  render() {}\n}\nexport function After() {}\n",
			[]string{"class C L1-6", "method render L5-5", "function After L7-7"}},
		{"comments in tag", "const A = () => <div /* c's */ title=\"x\" // it's\n  id=\"y\">it's</div>;\nexport function After() {}\n",
			[]string{"const A L1-1", "function After L3-3"}},
		{"distinct function expression name kept", "const handler = wrap(function inner() {});\nfunction After() {}\n",
			[]string{"const handler L1-1", "function inner L1-1", "function After L2-2"}},
		{"unclosed element falls back", "const a = <div>\nfunction After() {}\n",
			[]string{"const a L1-1", "function After L2-2"}},
	}
	for _, c := range cases {
		checkTSSyms(t, c.name, ParseTSX([]byte(c.src)), c.want)
	}
}

// TestParseTSX_NonJSXAngles checks that '<' and '/' outside JSX parse as
// before in JSX mode (and in TS mode): generic arrows and type parameters
// are not elements, and division is not a regex.
func TestParseTSX_NonJSXAngles(t *testing.T) {
	cases := []struct {
		name string
		src  string
		want []string
	}{
		{"generic fn type", "type F = <T>() => void;\nfunction After() {}\n",
			[]string{"type F L1-1", "function After L2-2"}},
		{"generic arrow comma", "const f = <T,>(x: T) => x;\nfunction After() {}\n",
			[]string{"const f L1-1", "function After L2-2"}},
		{"generic arrow extends", "const f = <T extends object>(x: T) => { return x; };\nfunction After() {}\n",
			[]string{"const f L1-1", "function After L2-2"}},
		{"comparisons", "const ok = a < b && c > d;\nfunction After() {}\n",
			[]string{"const ok L1-1", "function After L2-2"}},
		{"regex and division", "const r = /ab+c/g; const s = x / 2;\nfunction After() { return /[/}]/.test(s); }\n",
			[]string{"const r L1-1", "const s L1-1", "function After L2-2"}},
		{"chained division", "const n = a / b / c;\nfunction After() {}\n",
			[]string{"const n L1-1", "function After L2-2"}},
	}
	for _, c := range cases {
		checkTSSyms(t, c.name+" (tsx)", ParseTSX([]byte(c.src)), c.want)
		checkTSSyms(t, c.name+" (ts)", ParseTS([]byte(c.src)), c.want)
	}
}

// TestParseTS_AngleCastsNotJSX checks that plain TS mode (.ts/.mts/.cts)
// keeps `<T>x` type assertions out of JSX handling.
func TestParseTS_AngleCastsNotJSX(t *testing.T) {
	src := "function A() { const v = <Foo>bar; const w = <any>{ x: 1 }; return v; }\n" +
		"function B() { return <string>baz; }\n" +
		"function After() {}\n"
	checkTSSyms(t, "casts", ParseTS([]byte(src)), []string{
		"function A L1-1", "function B L2-2", "function After L3-3",
	})
}

// TestParseTS_RegexDoesNotCrossNewline: a '/' in regex position (here at
// the start of a continuation line) with no closing '/' on its line is
// division. Scanned as a regex it would run to the '/' on line 6 and
// swallow A's braces and the declaration of half.
func TestParseTS_RegexDoesNotCrossNewline(t *testing.T) {
	src := "const total = sum\n" +
		"  / count\n" +
		"function A() {\n" +
		"  return 1\n" +
		"}\n" +
		"const half = n / 2\n" +
		"const re = /[{]/g\n" +
		"function B() {}\n"
	want := []string{"const total L1-1", "function A L3-5", "const half L6-6", "const re L7-7", "function B L8-8"}
	checkTSSyms(t, "ts", ParseTS([]byte(src)), want)
	checkTSSyms(t, "tsx", ParseTSX([]byte(src)), want)
}

// TestParseTS_RegexAfterFailedProbeOnLine: a failed regex probe caches the
// rest of its line, but a later real regex on that line must still be
// found when the failed probe was inside an unclosed '[' at that point.
// Also a regex in a class field initializer (skipToStmtEnd).
func TestParseTS_RegexAfterFailedProbeOnLine(t *testing.T) {
	src := "function A(total, arr, s) {\n" +
		"  const v = total\n" +
		"    / arr[s.search(/'/g)]\n" +
		"  return v\n" +
		"}\n" +
		"function After() {}\n"
	want := []string{"function A L1-5", "function After L6-6"}
	checkTSSyms(t, "ts", ParseTS([]byte(src)), want)
	checkTSSyms(t, "tsx", ParseTSX([]byte(src)), want)

	// The mismatched element is not taken as JSX, so `</b>` reaches the
	// regex probe, which fails inside `[`.
	jsx := "function A(a, s) {\n" +
		"  return <a r={1}>x</b>{a[s.replace(/'/g, \"\")]};\n" +
		"}\n" +
		"export function After() {}\n"
	checkTSSyms(t, "mismatched element", ParseTSX([]byte(jsx)),
		[]string{"function A L1-3", "function After L4-4"})

	field := "class C { static re = /[<{]/g; m() {} }\nexport function After() {}\n"
	want = []string{"class C L1-1", "method m L1-1", "function After L2-2"}
	checkTSSyms(t, "class field regex (ts)", ParseTS([]byte(field)), want)
	checkTSSyms(t, "class field regex (tsx)", ParseTSX([]byte(field)), want)
}

// TestParseTSX_ProbesStayLinear guards the costs of failed probes: a JSX
// scan that never closes runs to EOF, and a regex probe with no close runs
// to the end of the line. Retried at every '<' or '/', both were
// quadratic (seconds at these sizes); they must stay well under that.
func TestParseTSX_ProbesStayLinear(t *testing.T) {
	inputs := map[string]string{
		"unclosed elements":  strings.Repeat("x = <a>{y}{z}\n", 30000),
		"unclosed classes":   strings.Repeat("/[", 200000),
		"bare element paren": strings.Repeat("x = <b>(y)\n", 30000),
		"mismatched tags":    strings.Repeat("x = <a>{<b>}</a>\n", 30000),
		"unclosed type args": strings.Repeat("x = <A<B\n", 30000),
		"template elements":  strings.Repeat("x = `${<a>{`\n", 30000),
		"parameter elements": "class C {\n" + strings.Repeat("  m(a = <a>{y}) {}\n", 30000) + "}\n",
		// Unbalanced parameters must not swallow the class's '}': each
		// unclosed class would deepen the scope stack.
		"unbalanced parameters": strings.Repeat("class C { m(a = /[/) {} }\n", 30000),
		// Each failed pattern or type annotation rescans what it covered.
		"unclosed pattern defaults":             strings.Repeat("const [a = (\n", 30000),
		"unclosed type annotations":             strings.Repeat("let a: A<(\n", 30000),
		"unclosed decorators":                   "class C {\n" + strings.Repeat("  @a(<b>{ m() {}\n", 30000),
		"unclosed decorators, balanced members": "class C {\n" + strings.Repeat("  @a( m() {}\n", 30000) + "}\n",
		// Blank and comment lines inside a type or a declaration list are
		// looked past once, not once per line.
		"blank lines in a type":      "declare const x: A" + strings.Repeat("\n", 200000) + "| B\n",
		"comment lines in a type":    "let x: A\n" + strings.Repeat("//x\n", 100000) + "& B = 1\n",
		"blank lines in a list":      "var a = 1" + strings.Repeat("\n", 200000) + ", b = 2\n",
		"comment lines in a list":    "var a = 1\n" + strings.Repeat("//x\n", 100000) + ", b = 2\n",
		"unclosed type arguments":    strings.Repeat("var a = b < c, d = e < f\n", 30000),
		"type arguments in one list": "var a = 1" + strings.Repeat(", b = c < d", 50000) + "\n",
		"nested unclosed type args":  "var a = " + strings.Repeat("b<", 100000) + "\n",
	}
	for name, src := range inputs {
		start := time.Now()
		ParseTSX([]byte(src))
		ParseTS([]byte(src))
		if d := time.Since(start); d > 2*time.Second {
			t.Errorf("%s (%d bytes): took %v, want linear", name, len(src), d)
		}
	}
}

// TestParseTSX_RegexAfterJSXBudget: once failed JSX probes exhaust their
// budget, later regexes must still be recognised. `<const T>` looks like
// an element that never closes, so each of these lines spends a whole-file
// scan; the regex's quote and brace must not desync what follows.
func TestParseTSX_RegexAfterJSXBudget(t *testing.T) {
	var b strings.Builder
	var want []string
	line := 1
	for i := 0; i < 6; i++ {
		fmt.Fprintf(&b, "export const a%d = <const T>(x: T) => x;\n", i)
		want = append(want, fmt.Sprintf("const a%d L%d-%d", i, line, line))
		line++
	}
	b.WriteString("const re = /it's {/;\n")
	want = append(want, fmt.Sprintf("const re L%d-%d", line, line))
	line++
	for i := 0; i < 200; i++ {
		fmt.Fprintf(&b, "function f%d() {\n  return %d\n}\n", i, i)
		want = append(want, fmt.Sprintf("function f%d L%d-%d", i, line, line+2))
		line += 3
	}
	checkTSSyms(t, "budget", ParseTSX([]byte(b.String())), want)
}

// TestParseTS_FunctionExpressionNamedLikeVar: a function expression named
// like the variable whose initializer holds it is one symbol, a function
// spanning the declaration; a same-named function in a later statement
// (no semicolons, ASI) stays separate and must not merge across code.
func TestParseTS_FunctionExpressionNamedLikeVar(t *testing.T) {
	cases := []struct {
		name string
		src  string
		want []string
	}{
		{"direct initializer", "var isArray = function isArray(x) {\n  return x\n}\nfunction After() {}\n",
			[]string{"function isArray L1-3", "function After L4-4"}},
		{"ASI assignment later", "let handler = null\nfunction setup() {\n  return 1\n}\nhandler = function handler(e) {\n  return e\n}\n",
			[]string{"let handler L1-1", "function setup L2-4", "function handler L5-7"}},
		{"ASI if block", "var fetchImpl = globalThis.fetch\nif (!fetchImpl) {\n  function fetchImpl() {}\n}\nfunction After() {}\n",
			[]string{"var fetchImpl L1-1", "function fetchImpl L3-3", "function After L5-5"}},
		{"comma ends declarator", "var a = 1, b = function a() {}\n",
			[]string{"var a L1-1", "var b L1-1", "function a L1-1"}},
		{"later declarator", "var a = 1, isArray = function isArray(x) {\n  return x\n}\nfunction After() {}\n",
			[]string{"var a L1-1", "function isArray L1-3", "function After L4-4"}},
		{"object literal not merged", "const o = { f: function o() {} }\n",
			[]string{"const o L1-1", "function o L1-1"}},
	}
	for _, c := range cases {
		checkTSSyms(t, c.name, ParseTSX([]byte(c.src)), c.want)
		checkTSSyms(t, c.name+" (ts)", ParseTS([]byte(c.src)), c.want)
	}
}

// TestParseTSX_ClosedGaps covers JSX the parser used to miss: generic
// elements, elements in method parameter defaults and template-literal ${},
// a bare `<b>(` element, and closing tags matched against the open ones.
// Each case would desync (a quote or brace in skipped text counted as code)
// without the fix; the declarations after it must survive with their spans.
func TestParseTSX_ClosedGaps(t *testing.T) {
	cases := []struct {
		name string
		src  string
		want []string
	}{
		{"generic element", "function A() { return <Table<Row> rows={r}>it's</Table>; }\nfunction After() {}\n",
			[]string{"function A L1-1", "function After L2-2"}},
		{"generic self-closing", "const t = <Table<Row> title=\"C:\\\" />;\nfunction After() {}\n",
			[]string{"const t L1-1", "function After L2-2"}},
		{"generic element, arrow type arg", "const t = <List<(x: A) => B> f={g}>it's</List>;\nfunction After() {}\n",
			[]string{"const t L1-1", "function After L2-2"}},
		{"method parameter default", "class C {\n  render(el = <p>it's</p>) {\n    return el\n  }\n  after() {}\n}\nfunction After() {}\n",
			[]string{"class C L1-6", "method render L2-4", "method after L5-5", "function After L7-7"}},
		{"template expression", "const s = `${<b>it's</b>}`;\nfunction After() {}\n",
			[]string{"const s L1-1", "function After L2-2"}},
		{"template in JSX expression", "const a = <p>{`${<b>it's</b>}`}</p>;\nfunction After() {}\n",
			[]string{"const a L1-1", "function After L2-2"}},
		{"bare element before paren", "function A() { return <b>(it's)</b>; }\nfunction After() {}\n",
			[]string{"function A L1-1", "function After L2-2"}},
		{"mismatched closing tag", "const a = x => <a>\nfunction Mid() { return 1 }\nconst s = \"</b>\"\nfunction After() {}\n",
			[]string{"const a L1-1", "function Mid L2-2", "const s L3-3", "function After L4-4"}},
		{"names and spaces still match", "const a = <Foo.Bar><svg:x><my-el>it's</ my-el ></svg:x></ Foo.Bar>;\nfunction After() {}\n",
			[]string{"const a L1-1", "function After L2-2"}},
		{"fragments match each other", "const a = <><>it's</></>;\nfunction After() {}\n",
			[]string{"const a L1-1", "function After L2-2"}},
	}
	for _, c := range cases {
		checkTSSyms(t, c.name, ParseTSX([]byte(c.src)), c.want)
	}
}

// TestParseTSX_BareAngleTypePositions: a bare `<T>` followed by a
// parameter list and '=>' or ':' stays a generic signature, not JSX.
func TestParseTSX_BareAngleTypePositions(t *testing.T) {
	cases := []struct {
		name string
		src  string
		want []string
	}{
		{"type alias", "type F = <T>() => void;\nfunction After() {}\n",
			[]string{"type F L1-1", "function After L2-2"}},
		{"annotation", "let f: <T>(x: T) => T;\nfunction After() {}\n",
			[]string{"let f L1-1", "function After L2-2"}},
		{"interface member", "interface I { m: <T>() => void }\nfunction After() {}\n",
			[]string{"interface I L1-1", "function After L2-2"}},
		{"call signature", "type C = { <T>(x: T): T };\nfunction After() {}\n",
			[]string{"type C L1-1", "function After L2-2"}},
		{"generic arrow comma", "const f = <T,>(x: T) => x;\nfunction After() {}\n",
			[]string{"const f L1-1", "function After L2-2"}},
	}
	for _, c := range cases {
		checkTSSyms(t, c.name+" (tsx)", ParseTSX([]byte(c.src)), c.want)
		checkTSSyms(t, c.name+" (ts)", ParseTS([]byte(c.src)), c.want)
	}
}

// TestParseTS_SignaturesSkipStringsAndRegexes: method parameter lists,
// return types and template ${} skip strings and same-line regexes whole,
// in both modes.
func TestParseTS_SignaturesSkipStringsAndRegexes(t *testing.T) {
	cases := []struct {
		name string
		src  string
		want []string
	}{
		{"regex in parameter default", "class C {\n  m(re = /[(']/) {}\n  n() {}\n}\nfunction After() {}\n",
			[]string{"class C L1-4", "method m L2-2", "method n L3-3", "function After L5-5"}},
		{"string in return type", "class C {\n  m(): '{' | '}' { return '{' }\n  n() {}\n}\nfunction After() {}\n",
			[]string{"class C L1-4", "method m L2-2", "method n L3-3", "function After L5-5"}},
		{"regex in template expression", "const s = `${t.replace(/'/g, \"\")}`;\nfunction After() {}\n",
			[]string{"const s L1-1", "function After L2-2"}},
		// Stray brackets are stepped over as SkipBalanced did; a stray
		// '}' is left to close the class.
		{"stray paren in interface", "interface I { a(): void) }\nfunction After() {}\n",
			[]string{"interface I L1-1", "function After L2-2"}},
		{"stray bracket in parameters", "class C {\n  m(a]) {\n  }\n  n() {}\n}\nfunction After() {}\n",
			[]string{"class C L1-5", "method m L2-3", "method n L4-4", "function After L6-6"}},
		{"unbalanced parameters", "class C { m(a = /[/) {} }\nfunction After() {}\n",
			[]string{"class C L1-1", "method m L1-1", "function After L2-2"}},
	}
	for _, c := range cases {
		checkTSSyms(t, c.name+" (tsx)", ParseTSX([]byte(c.src)), c.want)
		checkTSSyms(t, c.name+" (ts)", ParseTS([]byte(c.src)), c.want)
	}
}

// TestParseTS_ModifierNamedMembers: a class modifier keyword followed by
// '(' or '<' is a method's name (`get() {}`), followed by '=' or ':' a
// field's; before a name it is still a modifier.
func TestParseTS_ModifierNamedMembers(t *testing.T) {
	src := "class C {\n" +
		"  get() { return 1 }\n" +
		"  set(v) {}\n" +
		"  static() {}\n" +
		"  async() {}\n" +
		"  get<T>(k: T) {}\n" +
		"  static = 1;\n" +
		"  async: boolean\n" +
		"  get value() { return 1 }\n" +
		"  set value(v) {}\n" +
		"  static async foo() {}\n" +
		"  async *gen() {}\n" +
		"  *gen2() {}\n" +
		"  static {\n" +
		"  }\n" +
		"}\n" +
		"function After() {}\n"
	want := []string{"class C L1-16",
		"method get L2-2", "method set L3-3", "method static L4-4", "method async L5-5", "method get L6-6",
		"method value L9-9", "method value L10-10", "method foo L11-11", "method gen L12-12", "method gen2 L13-13",
		"function After L17-17"}
	checkTSSyms(t, "ts", ParseTS([]byte(src)), want)
	checkTSSyms(t, "tsx", ParseTSX([]byte(src)), want)
}

// TestParseTS_GeneratorStar: a '*' starts a generator method only after
// ';', '{', '}' or a modifier; at the start of a line after a field
// initializer without ';' it continues the initializer (no ASI before '*').
func TestParseTS_GeneratorStar(t *testing.T) {
	cases := []struct {
		name string
		src  string
		want []string
	}{
		{"multiplication continues field", "export class Store {\n  total = this.price\n    * qty(this.count);\n  add(item: Item) {\n    this.items.push(item);\n  }\n}\n",
			[]string{"class Store L1-7", "method add L4-6"}},
		{"after brace, semicolon and method", "class C {\n  *a() {}\n  x = 1;\n  *b() {}\n  m() {}\n  *c() {}\n}\nfunction After() {}\n",
			[]string{"class C L1-7", "method a L2-2", "method b L4-4", "method m L5-5", "method c L6-6", "function After L8-8"}},
		{"after modifiers and comments", "class C {\n  async *a() {}\n  static /* c */ *b() {}\n  x = 1; // c\n  *d() {}\n  private async\n  *e() {}\n}\n",
			[]string{"class C L1-8", "method a L2-2", "method b L3-3", "method d L5-5", "method e L7-7"}},
		{"same line", "class C { *a() {} *b() {} }\n",
			[]string{"class C L1-1", "method a L1-1", "method b L1-1"}},
	}
	for _, c := range cases {
		checkTSSyms(t, c.name+" (ts)", ParseTS([]byte(c.src)), c.want)
		checkTSSyms(t, c.name+" (tsx)", ParseTSX([]byte(c.src)), c.want)
	}
}

// TestParseTS_Destructuring: a destructuring declaration records every
// bound name (not keys, defaults or computed keys), each spanning the
// declaration from its keyword through the pattern's closing bracket; a
// declaration list records every declarator; patterns inside functions or
// for heads record nothing. The declaration after each case must survive.
func TestParseTS_Destructuring(t *testing.T) {
	cases := []struct {
		name string
		src  string
		want []string
	}{
		{"object and array",
			"export const { actions, reducer } = createSlice({ name: 'x' });\nexport const [first, second] = pair;\nfunction after() {}\n",
			[]string{"const actions L1-1", "const reducer L1-1", "const first L2-2", "const second L2-2", "function after L3-3"}},
		{"renames, defaults, computed and quoted keys",
			"const { a: b, c = 1, d: e = f({ x: '}' }), g = () => { return 1 }, h = `${'}'}`, i = /}/ } = obj;\n" +
				"let { [k]: v, 'str-key': s, 0: z, [`${a}`]: w } = obj;\nvar after = 1;\n",
			[]string{"const b L1-1", "const c L1-1", "const e L1-1", "const g L1-1", "const h L1-1", "const i L1-1",
				"let v L2-2", "let s L2-2", "let z L2-2", "let w L2-2", "var after L3-3"}},
		{"nested, rest and holes",
			"const { a: { b, c }, d: [e, f], ...rest } = x;\nconst [, second, , fourth = 4, ...others] = arr;\nconst [[n1, n2], { m }] = nested;\nfunction after() {}\n",
			[]string{"const b L1-1", "const c L1-1", "const e L1-1", "const f L1-1", "const rest L1-1",
				"const second L2-2", "const fourth L2-2", "const others L2-2",
				"const n1 L3-3", "const n2 L3-3", "const m L3-3", "function after L4-4"}},
		{"multi-line and typed",
			"export const {\n  alpha,\n  beta: {\n    gamma, // c\n  },\n}: Config = load();\n" +
				"const { a }: { a: string, b: number } = x, b = 2;\nconst c: Map<string, number> = new Map(), d = 3;\nexport class After {}\n",
			[]string{"const alpha L1-6", "const gamma L1-6", "const a L7-7", "const b L7-7", "const c L8-8", "const d L8-8",
				"class After L9-9"}},
		{"declaration lists",
			"var x = 1, y = function () { var inner, also; }, z;\nlet p = f(a, b), q = [1, 2], r = { s: 1, t: 2 };\n" +
				"var u = require('u')\n  , w = require('w');\nvar m = 1,\n  n = 2\nconst after = g(1, 2)\nh(3, 4), k = 5\n",
			[]string{"var x L1-1", "var y L1-1", "var z L1-1", "let p L2-2", "let q L2-2", "let r L2-2",
				"var u L3-3", "var w L4-4", "var m L5-5", "var n L6-6", "const after L7-7"}},
		{"generic arrows are not declarators",
			"const fn = <T,>(a: T) => a, g = <T, U>(a: T, b: U) => a, after = 1;\nfunction last() {}\n",
			[]string{"const fn L1-1", "const g L1-1", "const after L1-1", "function last L2-2"}},
		{"locals and for heads record nothing",
			"function f(xs) {\n  for (const { a, b } of xs) {}\n  const { c } = xs;\n  let [d] = xs;\n}\nfor (const { e } of ys) {}\nconst after = 1;\n",
			[]string{"function f L1-5", "const after L7-7"}},
		{"no dedupe with a function expression",
			"const { P } = x, Q = memo(function P() {\n});\nconst R = memo(function R() {\n});\n",
			[]string{"const P L1-1", "const Q L1-1", "function P L1-2", "function R L3-4"}},
		{"not a pattern",
			"const { a.b } = x;\nconst [a + 1] = y;\nfunction after() {}\n",
			[]string{"function after L3-3"}},
		{"namespace",
			"namespace N {\n  export const { a } = x, [b] = y;\n}\nfunction after() {}\n",
			[]string{"namespace N L1-3", "const a L2-2", "const b L2-2", "function after L4-4"}},
		{"commas in type arguments and parameters are not declarators",
			"export const fetchUser = createAsyncThunk<User, number, { state: RootState }>('u', async () => 1);\n" +
				"const x = foo<A, B, C>(), y = 1;\nlet v = new Foo<A, B,\n  C>()\nconst z = w as unknown as Foo<A, B, C>;\n" +
				"const fn = <A, B, C>(a: A) => a;\nconst f = <T = A, U = B>() => 1;\nconst g = <T, U,>(a: T) => a, h = 2;\n" +
				"const nested = m<Map<A, B>, C>(), k = 3;\nconst lt = a < b, c = d;\nfunction after() {}\n",
			[]string{"const fetchUser L1-1", "const x L2-2", "const y L2-2", "let v L3-3", "const z L5-5", "const fn L6-6",
				"const f L7-7", "const g L8-8", "const h L8-8", "const nested L9-9", "const k L9-9",
				"const lt L10-10", "const c L10-10", "function after L11-11"}},
		{"comparisons do not open type lists",
			"const a = x < y, b = 2, c = d >= e;\nconst m = new Map<A, Map<B, C>>(), n = 1;\nconst f = <\n  T,\n  U,\n>(a: T) => a, g = 1;\nfunction after() {}\n",
			[]string{"const a L1-1", "const b L1-1", "const c L1-1", "const m L2-2", "const n L2-2",
				"const f L3-3", "const g L6-6", "function after L7-7"}},
		{"a line of comparisons spends no budget",
			"var a = 1, b = x" + strings.Repeat(" < y", 3000) + "\nconst [d] = e, p = 1, q = f<A>(), r = 2;\n" +
				"class C {\n  @HostListener(\"click\") onClick() {}\n}\n",
			[]string{"var a L1-1", "var b L1-1", "const d L2-2", "const p L2-2", "const q L2-2", "const r L2-2",
				"class C L3-5", "method onClick L4-4"}},
		{"import expressions do not end the list",
			"const a = import('x'), b = 1, m = import.meta.url, n = 2;\nfunction after() {}\n",
			[]string{"const a L1-1", "const b L1-1", "const m L1-1", "const n L1-1", "function after L2-2"}},
		{"object type after an overload",
			"export declare function f(a?: string): boolean;\ndeclare const K: {\n  readonly a: { b: 1 };\n};\nexport type T = {\n  [k in X]: true;\n};\nfunction after() {}\n",
			[]string{"function f L1-1", "const K L2-2", "type T L5-5", "function after L8-8"}},
	}
	for _, c := range cases {
		checkTSSyms(t, c.name+" (ts)", ParseTS([]byte(c.src)), c.want)
		checkTSSyms(t, c.name+" (tsx)", ParseTSX([]byte(c.src)), c.want)
	}
}

// TestParseTS_Decorators: decorators (`@a`, `@a.b`, `@a<T>(...)`, `@(e)`)
// before a class or member are skipped whole, leaving the member start
// state as if they weren't there, so a member on the same line (or a
// generator after them) is still found and their arguments cannot desync.
func TestParseTS_Decorators(t *testing.T) {
	cases := []struct {
		name string
		src  string
		want []string
	}{
		{"angular",
			"@Component({ selector: 'app-x' })\nexport class XComponent {\n  @Input() name: string;\n" +
				"  @Output() changed = new EventEmitter<string>();\n  @HostListener('click', ['$event']) onClick(e: Event) {\n" +
				"    this.changed.emit(this.name);\n  }\n  @ViewChild('ref')\n  ref: ElementRef;\n  ngOnInit() {}\n}\nexport function after() {}\n",
			[]string{"class XComponent L2-11", "method onClick L5-7", "method ngOnInit L10-10", "function after L12-12"}},
		{"member forms",
			"class C {\n" +
				"  @a.b.c m1() {}\n" +
				"  @dec<string>({ x: () => { return '}' } }) m2() {}\n" +
				"  @one @two() @three.x(`}`, [1, { y: /}/ }]) m3() {}\n" +
				"  @one\n" +
				"  @two()\n" +
				"  m4() {}\n" +
				"  @Input() private readonly x = 1;\n" +
				"  @Input() static async m5() {}\n" +
				"  @HostBinding('class') get cls() { return '' }\n" +
				"  @dec set val(v) {}\n" +
				"  @dec() *gen() {}\n" +
				"  total = 1\n" +
				"  @dec\n" +
				"  *gen2() {}\n" +
				"  constructor(@Inject(TOKEN) private x: X, @Optional() y?: Y) {}\n" +
				"  @(foo.bar()) m6() {}\n" +
				"  @dec() field: string\n" +
				"  @dec m7() {}\n" +
				"}\nfunction after() {}\n",
			[]string{"class C L1-20", "method m1 L2-2", "method m2 L3-3", "method m3 L4-4", "method m4 L7-7",
				"method m5 L9-9", "method cls L10-10", "method val L11-11", "method gen L12-12", "method gen2 L15-15",
				"method constructor L16-16", "method m6 L17-17", "method m7 L19-19", "function after L21-21"}},
		{"unclosed decorator arguments",
			"class C {\n  @dec(() => (x) m() {}\n  n() {}\n}\nfunction after() {}\n",
			[]string{"class C L1-4", "method n L3-3", "function after L5-5"}},
		{"top level",
			"@dec export class A {}\nexport @dec class B {}\n@dec() export default class C {}\n@a.b({ x: [1, 2] })\n@c\nexport abstract class D {\n  m() {}\n}\nfunction after() {}\n",
			[]string{"class A L1-1", "class B L2-2", "class C L3-3", "class D L6-8", "method m L7-7", "function after L9-9"}},
	}
	for _, c := range cases {
		checkTSSyms(t, c.name+" (ts)", ParseTS([]byte(c.src)), c.want)
		checkTSSyms(t, c.name+" (tsx)", ParseTSX([]byte(c.src)), c.want)
	}
	jsx := "@observer\nclass Comp extends React.Component {\n  @observable count = 0;\n  @action.bound inc() { this.count++ }\n" +
		"  render() { return <div onClick={this.inc}>@{this.count} a@b.c</div> }\n}\nfunction after() {}\n"
	checkTSSyms(t, "jsx", ParseTSX([]byte(jsx)), []string{"class Comp L2-6", "method inc L4-4", "method render L5-5", "function after L7-7"})
}
