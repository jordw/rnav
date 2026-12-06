// Command fixturecorpus writes a differential-test corpus for the Rust
// parser port: every string literal in the given Go test files (the parser
// tests' inline sources and FuzzParsers' adversarial seeds) as a file per
// target extension, plus deterministic mutants of each (truncations, byte
// flips, splices with another fixture). Test tooling only.
//
//	go run ./internal/codeindex/ondemand/cmd/fixturecorpus -out DIR -mutants 20 FILE_test.go...
package main

import (
	"flag"
	"fmt"
	"go/ast"
	"go/parser"
	"go/token"
	"math/rand"
	"os"
	"path/filepath"
	"strconv"
	"strings"
)

func main() {
	out := flag.String("out", "", "output dir")
	mutants := flag.Int("mutants", 10, "mutants per fixture")
	from := flag.String("from", "", "file listing source files to use whole (with -sample) instead of Go test literals")
	sample := flag.Int("sample", 200, "with -from: how many of the listed files (every k-th)")
	extList := flag.String("exts", "", "comma-separated extensions to write each input as, instead of the parsers' set (step 3: the classifier's)")
	alpha := flag.String("alpha", "", "extra bytes for the mutation alphabet")
	flag.Parse()
	var lits [][]byte
	seen := map[string]bool{}
	fset := token.NewFileSet()
	if *from != "" {
		data, err := os.ReadFile(*from)
		if err != nil {
			panic(err)
		}
		var paths []string
		for _, l := range strings.Split(string(data), "\n") {
			if l != "" {
				paths = append(paths, l)
			}
		}
		step := max(1, len(paths)/(*sample))
		for i := 0; i < len(paths); i += step {
			if b, err := os.ReadFile(paths[i]); err == nil && len(b) >= 2 && len(b) < 200000 {
				lits = append(lits, b)
			}
		}
	}
	for _, f := range flag.Args() {
		af, err := parser.ParseFile(fset, f, nil, 0)
		if err != nil {
			panic(err)
		}
		ast.Inspect(af, func(n ast.Node) bool {
			if bl, ok := n.(*ast.BasicLit); ok && bl.Kind == token.STRING {
				if s, err := strconv.Unquote(bl.Value); err == nil && len(s) >= 2 && !seen[s] {
					seen[s] = true
					lits = append(lits, []byte(s))
				}
			}
			return true
		})
	}
	exts := []string{".go", ".py", ".ts", ".tsx"}
	exts = append(exts, ".rb", ".erb") // step 1d: Ruby, ERB
	exts = append(exts, ".lua", ".yaml")
	exts = append(exts, ".cs", ".swift", ".php")
	exts = append(exts, ".cpp", ".zig", ".rs") // step 1a
	if *extList != "" {
		exts = strings.Split(*extList, ",")
	}
	rng := rand.New(rand.NewSource(1))
	alphabet := []byte("{}()[]<>/*\"'`\\\n\r\t =;:,.@#$!?|&+-_aZ9\xc3\xa9\xff")
	alphabet = append(alphabet, *alpha...)
	n := 0
	write := func(data []byte) {
		for _, e := range exts {
			p := filepath.Join(*out, fmt.Sprintf("%06d%s", n, e))
			if err := os.WriteFile(p, data, 0o644); err != nil {
				panic(err)
			}
		}
		n++
	}
	if err := os.MkdirAll(*out, 0o755); err != nil {
		panic(err)
	}
	for _, l := range lits {
		write(l)
	}
	for _, l := range lits {
		for m := 0; m < *mutants; m++ {
			d := append([]byte(nil), l...)
			switch m % 4 {
			case 0: // truncate
				d = d[:rng.Intn(len(d))]
			case 1: // flip bytes to delimiter-ish ones
				for k := 0; k < 1+rng.Intn(4); k++ {
					d[rng.Intn(len(d))] = alphabet[rng.Intn(len(alphabet))]
				}
			case 2: // splice with another fixture
				o := lits[rng.Intn(len(lits))]
				i, j := rng.Intn(len(d)+1), rng.Intn(len(o)+1)
				d = append(append(append([]byte(nil), d[:i]...), o[j:]...), d[i:]...)
			case 3: // insert / delete a run
				i := rng.Intn(len(d))
				if rng.Intn(2) == 0 {
					d = append(d[:i], d[i+rng.Intn(len(d)-i):]...)
				} else {
					ins := make([]byte, 1+rng.Intn(6))
					for k := range ins {
						ins[k] = alphabet[rng.Intn(len(alphabet))]
					}
					d = append(append(append([]byte(nil), d[:i]...), ins...), d[i:]...)
				}
			}
			write(d)
		}
	}
	fmt.Fprintf(os.Stderr, "fixturecorpus: %d literals, %d inputs x %d exts\n", len(lits), n, len(exts))
}
