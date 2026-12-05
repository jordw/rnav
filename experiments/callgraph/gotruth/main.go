// gotruth type-checks Go packages and prints every call expression with the
// function it really calls, as JSON lines. It is the answer key for the
// lexical call-graph measurement (../score).
//
//	cd <repo> && gotruth ./pkg/kubelet/... > truth.jsonl
package main

import (
	"encoding/json"
	"fmt"
	"go/ast"
	"go/token"
	"go/types"
	"os"
	"path/filepath"
	"strings"

	"golang.org/x/tools/go/packages"
)

// Call is one call site and its type-checked target.
type Call struct {
	File    string `json:"file"`               // caller, repo-relative
	Line    int    `json:"line"`               // line of the callee name
	Name    string `json:"name"`               // callee name as written
	Kind    string `json:"kind"`               // func | method | iface | external
	Qual    string `json:"qual"`               // selector qualifier as written ("" for a bare call)
	DefFile string `json:"def_file,omitempty"` // repo-relative; "" for iface/external
	DefLine int    `json:"def_line,omitempty"`
}

func main() {
	root, _ := os.Getwd()
	root, _ = filepath.EvalSymlinks(root)
	cfg := &packages.Config{Mode: packages.NeedName | packages.NeedFiles | packages.NeedSyntax |
		packages.NeedTypes | packages.NeedTypesInfo | packages.NeedImports | packages.NeedDeps}
	pkgs, err := packages.Load(cfg, os.Args[1:]...)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	enc := json.NewEncoder(os.Stdout)
	rel := func(p string) (string, bool) {
		p, _ = filepath.EvalSymlinks(p)
		r, err := filepath.Rel(root, p)
		if err != nil || strings.HasPrefix(r, "..") {
			return "", false
		}
		return r, true
	}
	for _, pkg := range pkgs {
		if len(pkg.Errors) > 0 {
			fmt.Fprintf(os.Stderr, "%s: %d errors, skipped: %v\n", pkg.PkgPath, len(pkg.Errors), pkg.Errors[0])
			continue
		}
		for _, f := range pkg.Syntax {
			fname := pkg.Fset.File(f.Pos()).Name()
			if strings.HasSuffix(fname, "_test.go") {
				continue
			}
			ast.Inspect(f, func(n ast.Node) bool {
				ce, ok := n.(*ast.CallExpr)
				if !ok {
					return true
				}
				var id *ast.Ident
				qual := ""
				switch fn := ast.Unparen(ce.Fun).(type) {
				case *ast.Ident:
					id = fn
				case *ast.SelectorExpr:
					id = fn.Sel
					qual = exprString(fn.X)
				case *ast.IndexExpr: // generic instantiation f[T](...)
					if x, ok := fn.X.(*ast.Ident); ok {
						id = x
					} else if s, ok := fn.X.(*ast.SelectorExpr); ok {
						id, qual = s.Sel, exprString(s.X)
					}
				}
				if id == nil {
					return true
				}
				fobj, ok := pkg.TypesInfo.Uses[id].(*types.Func)
				if !ok {
					return true // builtin, conversion, func value
				}
				c := Call{Name: id.Name, Qual: qual, Line: pkg.Fset.Position(id.Pos()).Line}
				c.File, _ = rel(pkg.Fset.Position(id.Pos()).Filename)
				sig := fobj.Type().(*types.Signature)
				switch {
				case sig.Recv() != nil && types.IsInterface(sig.Recv().Type()):
					c.Kind = "iface"
				default:
					pos := fobj.Origin().Pos()
					if !pos.IsValid() {
						c.Kind = "external"
						break
					}
					p := pkgFset(pkgs, pkg).Position(pos)
					if r, ok := rel(p.Filename); ok {
						c.DefFile, c.DefLine = r, p.Line
						c.Kind = "func"
						if sig.Recv() != nil {
							c.Kind = "method"
						}
					} else {
						c.Kind = "external"
					}
				}
				enc.Encode(c)
				return true
			})
		}
	}
}

// pkgFset: all packages loaded together share one FileSet.
func pkgFset(_ []*packages.Package, p *packages.Package) *token.FileSet { return p.Fset }

func exprString(e ast.Expr) string {
	switch x := e.(type) {
	case *ast.Ident:
		return x.Name
	case *ast.SelectorExpr:
		return exprString(x.X) + "." + x.Sel.Name
	case *ast.CallExpr:
		return exprString(x.Fun) + "()"
	case *ast.ParenExpr:
		return exprString(x.X)
	case *ast.StarExpr:
		return exprString(x.X)
	case *ast.IndexExpr:
		return exprString(x.X) + "[]"
	}
	return "?"
}
