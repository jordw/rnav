package ondemand

import (
	"strings"
	"testing"
)

// adversarialSeeds are inputs crafted to hit lexer/parser edge cases across the
// languages: unterminated tokens, lone delimiters, deep nesting, raw-string and
// lifetime starts, truncated headers, and non-UTF-8. They double as a regression
// corpus: `go test` runs every seed through every parser (below), and any panic
// fails the run.
var adversarialSeeds = [][]byte{
	nil, {}, []byte(" "), []byte("\n\n\n"), []byte("\t\t"),
	[]byte(`"unterminated string`),
	[]byte("'"), []byte("''"), []byte("'a"),
	[]byte("/* unterminated block comment"),
	[]byte("//"), []byte("#"), []byte("--"),
	[]byte("`"), []byte("``"),
	[]byte(`fn f<'a>(x: &'a T`),          // rust lifetime, truncated
	[]byte(`r#"`), []byte(`R"(`),          // rust / c++ raw string starts
	[]byte("--[[ unterminated lua long comment"),
	[]byte("=begin\n"),                    // ruby block comment start
	[]byte(`"""`), []byte(`'''`),          // python triple-quote starts
	[]byte("\\"), []byte("\"\\"), []byte("'\\"),
	[]byte(strings.Repeat("{", 4000)),
	[]byte(strings.Repeat("(", 4000)),
	[]byte(strings.Repeat("<", 2000)),
	[]byte(strings.Repeat("[[", 2000)),
	[]byte("def f(\n"),
	[]byte("class C:\n    def m(self"),
	[]byte("func F() {"),
	[]byte("interface I<T extends"),
	[]byte("template<typename"),
	[]byte("\xff\xfe\x00\x01 \xc3\x28 garbage"), // invalid UTF-8
	[]byte("package p\nfunc F() int { return 1 }\n"),
	[]byte("class A { def m = { x => x } }"),
}

// FuzzParsers feeds arbitrary bytes to every registered parser RAW — bypassing
// Parse's safeParse recovery — so a panic fails the fuzz run instead of being
// swallowed. Run actively with:
//
//	go test ./internal/codeindex/ondemand/ -run=x -fuzz=FuzzParsers
//
// Under a plain `go test` the seed corpus alone is exercised (no panics == pass).
func FuzzParsers(f *testing.F) {
	for _, s := range adversarialSeeds {
		f.Add(s)
	}
	exts := make([]string, 0, len(parsers))
	for ext := range parsers {
		exts = append(exts, ext)
	}
	f.Fuzz(func(t *testing.T, data []byte) {
		for _, ext := range exts {
			parsers[ext]("fuzz"+ext, data) // raw: a panic here fails the test
		}
	})
}

// TestSafeParse_RecoversPanic verifies the production backstop: a panicking
// parser degrades to nil rather than crashing the command, and a normal parser
// still returns its result through the wrapper.
func TestSafeParse_RecoversPanic(t *testing.T) {
	got := safeParse(func(string, []byte) []SymbolInfo { panic("boom") }, "x.go", nil)
	if got != nil {
		t.Errorf("safeParse should return nil on panic, got %v", got)
	}
	got = safeParse(
		func(string, []byte) []SymbolInfo { return []SymbolInfo{{Name: "ok"}} },
		"x.go", nil)
	if len(got) != 1 || got[0].Name != "ok" {
		t.Errorf("safeParse should pass through a normal result, got %v", got)
	}
}

// TestParsers_NoPanicOnSeeds runs the adversarial corpus through the real Parse
// entry point (with recovery) for every extension — a fast guard that the
// dispatch + recovery path is panic-free even outside `-fuzz`.
func TestParsers_NoPanicOnSeeds(t *testing.T) {
	exts := []string{".go", ".py", ".ts", ".rs", ".java", ".cs", ".cpp", ".kt",
		".swift", ".php", ".scala", ".lua", ".zig", ".rb", ".js", ".tsx", ".yml", ".erb"}
	for _, data := range adversarialSeeds {
		for _, ext := range exts {
			_ = Parse("seed"+ext, data)
		}
	}
}
