package loops

import (
	"reflect"
	"strings"
	"testing"
)

// TestCRLFMatchesLF: a file with CRLF line endings has the same loops, at the
// same lines and columns, as its LF twin.
func TestCRLFMatchesLF(t *testing.T) {
	for path, src := range map[string]string{
		"a.rb":  "def f(items)\n  items.each do |x|\n    puts x + \\\n      1\n  end\n  while y\n    z\n  end\n  s = <<~EOS\n    text\n  EOS\n  [1].map { |v| v }\n  total = xs \\\n    .each do |v|\n    v\n  end\nend\n",
		"a.erb": "<% items.each do |x| %>\n  <%= x %>\n<% end %>\n",
		"a.py":  "def f(xs):\n    for x in xs:\n\n        print(x)\n\n    while True:\n        break\n",
		"a.js":  "function f(xs) {\n  for (const x of xs) {\n    g(`a\n${x}`);\n  }\n  xs.forEach(x => {\n    h(x);\n  });\n}\n",
		"a.go":  "package a\n\nfunc f(xs []int) {\n\tfor _, x := range xs {\n\t\t_ = x\n\t}\n}\n",
		"a.c":   "#define M(x) \\\n  ((x) + 1)\nint f(int n) {\n  while (n--) {\n    g();\n  }\n}\n",
	} {
		lf := Analyze(path, []byte(src)).Loops
		crlf := Analyze(path, []byte(strings.ReplaceAll(src, "\n", "\r\n"))).Loops
		if len(lf) == 0 {
			t.Errorf("%s: no loops found in the LF fixture", path)
		}
		if !reflect.DeepEqual(lf, crlf) {
			t.Errorf("%s: CRLF loops differ\n  lf:   %+v\n  crlf: %+v", path, lf, crlf)
		}
	}
}
