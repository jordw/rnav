package ondemand

import (
	"fmt"
	"strings"
	"testing"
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
			[]string{"const Panel L1-3", "function After L4-4"}},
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
// keeps `<T>x` type assertions out of JSX handling, and that a '/' with no
// closing '/' on its line is not scanned as a regex across lines.
func TestParseTS_AngleCastsNotJSX(t *testing.T) {
	src := "function A() { const v = <Foo>bar; const w = <any>{ x: 1 }; return v; }\n" +
		"function B() { return <string>baz; }\n" +
		"function C() { let x = 1;\n  x = (x) /\n    2; }\n" +
		"function After() {}\n"
	checkTSSyms(t, "casts", ParseTS([]byte(src)), []string{
		"function A L1-1", "function B L2-2", "function C L3-5", "function After L6-6",
	})
}
