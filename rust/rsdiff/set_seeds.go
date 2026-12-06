//go:build ignore

// set_seeds harvests the seeds of structedit's own tests for set_diff.py
// (rust/SPIKE-step4-set.md): every setCase / Op literal in set_test.go and
// set_fuzz_test.go (consts resolved), every f.Add, every FuzzSet corpus file,
// and every string literal (as a pool of documents, paths and values).
//
//	go run rust/rsdiff/set_seeds.go internal/structedit > seeds.bin
//
// Output: framed records (uint32 LE length + bytes), each record a kind
// byte then fields: 'C' format(j|y) src path value flags(1 string, 2 delete,
// 4 create) for a case; 'S' text for a pooled literal.
package main

import (
	"bufio"
	"encoding/binary"
	"go/ast"
	"go/parser"
	"go/token"
	"os"
	"path/filepath"
	"strconv"
	"strings"
)

var w = bufio.NewWriter(os.Stdout)

func put(fields ...string) {
	var b []byte
	for _, f := range fields {
		b = binary.LittleEndian.AppendUint32(b, uint32(len(f)))
		b = append(b, f...)
	}
	binary.Write(w, binary.LittleEndian, uint32(len(b)))
	w.Write(b)
}

func main() {
	dir := os.Args[1]
	fset := token.NewFileSet()
	consts := map[string]string{}
	var files []*ast.File
	for _, name := range []string{"set_test.go", "set_fuzz_test.go"} {
		f, err := parser.ParseFile(fset, filepath.Join(dir, name), nil, 0)
		if err != nil {
			panic(err)
		}
		files = append(files, f)
		for _, d := range f.Decls {
			if g, ok := d.(*ast.GenDecl); ok && g.Tok == token.CONST {
				for _, s := range g.Specs {
					vs := s.(*ast.ValueSpec)
					for i, n := range vs.Names {
						if i < len(vs.Values) {
							if v, ok := str(vs.Values[i], consts); ok {
								consts[n.Name] = v
							}
						}
					}
				}
			}
		}
	}
	for _, f := range files {
		ast.Inspect(f, func(n ast.Node) bool {
			switch x := n.(type) {
			case *ast.BasicLit:
				if x.Kind == token.STRING {
					if v, err := strconv.Unquote(x.Value); err == nil {
						put("S", v)
					}
				}
			case *ast.CompositeLit:
				caseLit(x, consts)
			case *ast.CallExpr:
				if sel, ok := x.Fun.(*ast.SelectorExpr); ok && sel.Sel.Name == "Add" && len(x.Args) == 4 {
					src, ok1 := str(x.Args[0], consts)
					path, ok2 := str(x.Args[1], consts)
					val, ok3 := str(x.Args[2], consts)
					fl, ok4 := num(x.Args[3])
					if ok1 && ok2 && ok3 && ok4 {
						fuzzCase(src, path, val, fl)
					}
				}
			}
			return true
		})
	}
	corpus, _ := filepath.Glob(filepath.Join(dir, "testdata", "fuzz", "FuzzSet", "*"))
	for _, p := range corpus {
		data, _ := os.ReadFile(p)
		lines := strings.Split(strings.TrimSpace(string(data)), "\n")
		if len(lines) != 5 {
			continue
		}
		var vals []string
		for _, l := range lines[1:] {
			i := strings.IndexByte(l, '(')
			inner := l[i+1 : len(l)-1]
			if strings.HasPrefix(l, "byte(") {
				r, _, _, err := strconv.UnquoteChar(inner[1:len(inner)-1], '\'')
				if err != nil {
					panic(err)
				}
				vals = append(vals, string(rune(r)))
				continue
			}
			v, err := strconv.Unquote(inner)
			if err != nil {
				panic(err)
			}
			vals = append(vals, v)
		}
		fuzzCase(vals[0], vals[1], vals[2], int(vals[3][0]))
	}
	w.Flush()
}

// fuzzCase: FuzzSet's flags (1 YAML, 2 delete, 4 string, 8 create).
func fuzzCase(src, path, val string, fl int) {
	format := "j"
	if fl&1 != 0 {
		format = "y"
	}
	out := 0
	if fl&4 != 0 {
		out |= 1
	}
	if fl&2 != 0 {
		out |= 2
	}
	if fl&8 != 0 {
		out |= 4
	}
	put("C", format, src, path, val, string(rune('0'+out)))
}

func caseLit(x *ast.CompositeLit, consts map[string]string) {
	var src, path, val string
	var hasSrc, hasOp bool
	fl := 0
	opLit := func(op *ast.CompositeLit) {
		hasOp = true
		for _, oe := range op.Elts {
			okv, ok := oe.(*ast.KeyValueExpr)
			if !ok {
				continue
			}
			switch okv.Key.(*ast.Ident).Name {
			case "Path":
				path, _ = str(okv.Value, consts)
			case "Value":
				val, _ = str(okv.Value, consts)
			case "String":
				fl |= 1
			case "Delete":
				fl |= 2
			case "Create":
				fl |= 4
			}
		}
	}
	// Positional: {name, src, Op{...}, want}.
	if len(x.Elts) >= 3 {
		if op, ok := x.Elts[2].(*ast.CompositeLit); ok {
			if id, ok := op.Type.(*ast.Ident); ok && id.Name == "Op" {
				src, hasSrc = str(x.Elts[1], consts)
				opLit(op)
			}
		}
	}
	for _, e := range x.Elts {
		kv, ok := e.(*ast.KeyValueExpr)
		if !ok {
			continue
		}
		k, _ := kv.Key.(*ast.Ident)
		if k == nil {
			continue
		}
		switch k.Name {
		case "src":
			src, hasSrc = str(kv.Value, consts)
		case "op":
			if op, ok := kv.Value.(*ast.CompositeLit); ok {
				opLit(op)
			}
		}
	}
	if hasSrc && hasOp {
		for _, f := range []string{"j", "y"} {
			put("C", f, src, path, val, string(rune('0'+fl)))
		}
	}
}

func num(e ast.Expr) (int, bool) {
	if c, ok := e.(*ast.CallExpr); ok && len(c.Args) == 1 {
		e = c.Args[0]
	}
	if b, ok := e.(*ast.BasicLit); ok && b.Kind == token.INT {
		n, err := strconv.Atoi(b.Value)
		return n, err == nil
	}
	return 0, false
}

func str(e ast.Expr, consts map[string]string) (string, bool) {
	switch x := e.(type) {
	case *ast.BasicLit:
		if x.Kind == token.STRING {
			v, err := strconv.Unquote(x.Value)
			return v, err == nil
		}
	case *ast.Ident:
		v, ok := consts[x.Name]
		return v, ok
	case *ast.CallExpr: // []byte(x), string(x)
		if len(x.Args) == 1 {
			return str(x.Args[0], consts)
		}
	case *ast.BinaryExpr:
		if x.Op == token.ADD {
			a, ok1 := str(x.X, consts)
			b, ok2 := str(x.Y, consts)
			return a + b, ok1 && ok2
		}
	case *ast.ParenExpr:
		return str(x.X, consts)
	}
	return "", false
}
