package refs

import (
	"go/parser"
	"go/token"
	"sort"
	"testing"
)

// allLangs is every classifier table, in a fixed order, generic last.
func allLangs() []*lang {
	seen := map[*lang]bool{}
	var out []*lang
	for _, m := range []map[string]*lang{langByExt, langByBase} {
		for _, lg := range m {
			if !seen[lg] {
				seen[lg] = true
				out = append(out, lg)
			}
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].name < out[j].name })
	return append(out, langGeneric)
}

var classifySeeds = []string{
	"", "'", "\"", "`", "/*", "//", "#", "--[[", "[[", "<<EOF\n", "<<<'X'\n", "=begin\n",
	"r#\"", "R\"(", "@\"", "$@\"", "\"\"\"", "'''", "f'{", "f\"{x:{y}}\"", "rf'''{a!r:#x}'''",
	"`${`${", "`${'}'}`", "x = /\"/g", "</a>", "<A />", "a / b / c", "return /'/",
	"'a", "'\\u{1F600}'", "b'\\''", "1'000", "#\"x\"#", "#\"\"\"\nx\"\"\"#",
	"\\\\line\n", "@\"q\"", "key: don't 'x'", "${#x} $#", "\xff\xfe'\"",
	"s := `a\r\nb`", "/* /* */ */", "--[==[ x ]==]",
}

// FuzzClassify feeds arbitrary bytes to every language table: no panic, and
// the ranges are in bounds, non-empty, sorted and disjoint (classOf relies on
// that). Run actively with:
//
//	go test ./internal/refs -run=x -fuzz=FuzzClassify
func FuzzClassify(f *testing.F) {
	for _, s := range classifySeeds {
		f.Add([]byte(s))
	}
	langs := allLangs()
	f.Fuzz(func(t *testing.T, src []byte) {
		for _, lg := range langs {
			if err := checkRanges(len(src), classifiedRanges(src, lg)); err != nil {
				t.Fatalf("%s: %v\nsrc: %q", lg.name, err, src)
			}
		}
	})
}

// FuzzClassifyGo is the go/scanner differential on fuzzed input: whenever
// go/parser accepts the bytes as a file, every identifier must classify Code
// and every comment/string/char byte must not. (Token-level validity alone is
// not enough: 1'a' scans, but the classifier reads that ' as a C++ digit
// separator, and no Go program holds it.)
//
//	go test ./internal/refs -run=x -fuzz=FuzzClassifyGo
func FuzzClassifyGo(f *testing.F) {
	for _, s := range []string{
		"package p\nvar s = `a\\` + \"b\\\"\" + 'c' // x\n",
		"package p\nvar x = '\\'' + y /* z */ + \"/*\" + `//`",
		"package p\nvar a = b / c /* d */ / e\n",
		"package p\nfunc f() { s := \"#\" + `'` + \"`\"; _ = s }\n",
		"package p\nvar r, t = '\"', \"'\" + `\r\n` // \r\n",
		"package p\n/* a\n// b */ type T struct{ F int `json:\"f\"` }\n",
	} {
		f.Add([]byte(s))
	}
	f.Fuzz(func(t *testing.T, src []byte) {
		if _, err := parser.ParseFile(token.NewFileSet(), "x.go", src, parser.ParseComments); err != nil {
			return
		}
		if msgs := goDiff(src); len(msgs) > 0 {
			t.Fatalf("src %q:\n%v", src, msgs)
		}
	})
}
