//! Ports of internal/codeindex/ondemand/parse_go_test.go: the Go parser's raw
//! result (go::parse_go: symbols with receivers, imports with aliases).

mod go_common;

use go_common::s;
use parsers::go::parse_go;

/// TestParseGo_Fixture. The fixture also documents two known gaps (`init`
/// recorded as a function, `_` as a constant) and that `*` is stripped from
/// pointer receivers.
#[test]
fn parse_go_fixture() {
    let src = r#"// file comment
package foo

import (
	"fmt"
	_ "embed"
	alias "some/path"
	. "dotimport"
)

import "single/import"

type Foo struct {
	Name string
	Age  int
}

type (
	Bar int
	Baz string
)

type Generic[T comparable] struct {
	Value T
}

type Aliased = Foo

const Version = "1.0"

const (
	A = iota
	B
	C
)

var globalMap = map[string]int{
	"a": 1,
	"b": 2,
}

var (
	X int
	Y string
)

func Free(x int) (int, error) {
	// func Shadow() // this should not count
	s := "func Shadow() {}"
	_ = s
	return x + 1, nil
}

func (f *Foo) Method(y string) error {
	return nil
}

func (b Bar) Other() {}

func FnGeneric[T any](x T) T {
	return x
}

// func init() — known gap: the parser records it as a function even though
// init functions are not callable by user code. Filtering them out would
// require a post-parse step. The test documents what the parser actually
// produces so a future fix can be detected immediately.
func init() {
	_ = "setup"
}

// Blank identifier in a const block — known gap: the parser records "_"
// as a constant name. The blank identifier is a valid identifier token so
// the parser captures it; a callers that care should filter it out.
const (
	_ = iota
	First
	Second
)

// Pointer receiver on a non-struct type — should work identically to a
// value receiver: receiver type is "Bar" (the '*' is stripped).
func (b *Bar) PtrMethod() {}
"#;
    let r = parse_go(src.as_bytes());
    let want: &[(&str, &str, &str)] = &[
        ("struct", "Foo", ""),
        ("type", "Bar", ""),
        ("type", "Baz", ""),
        ("struct", "Generic", ""),
        ("type", "Aliased", ""),
        ("constant", "Version", ""),
        ("constant", "A", ""),
        ("constant", "B", ""),
        ("constant", "C", ""),
        ("variable", "globalMap", ""),
        ("variable", "X", ""),
        ("variable", "Y", ""),
        ("function", "Free", ""),
        ("method", "Method", "Foo"),
        ("method", "Other", "Bar"),
        ("function", "FnGeneric", ""),
        // Known gap: init functions are recorded.
        ("function", "init", ""),
        // Known gap: the blank identifier is recorded as a constant name.
        ("constant", "_", ""),
        ("constant", "First", ""),
        ("constant", "Second", ""),
        // Pointer receiver: '*' is stripped.
        ("method", "PtrMethod", "Bar"),
    ];
    let got: Vec<(&str, String, String)> = r.symbols.iter().map(|x| (x.typ, s(&x.name), s(&x.receiver))).collect();
    let want: Vec<(&str, String, String)> = want.iter().map(|&(t, n, rc)| (t, n.to_string(), rc.to_string())).collect();
    assert_eq!(got, want);
    // The "func Shadow()" strings inside the function body produce no symbol.
    assert!(r.symbols.iter().all(|x| x.name != b"Shadow"));

    let imps: Vec<(String, String)> = r.imports.iter().map(|i| (s(&i.alias), s(&i.path))).collect();
    let want_imps = [("", "fmt"), ("_", "embed"), ("alias", "some/path"), (".", "dotimport"), ("", "single/import")];
    let want_imps: Vec<(String, String)> = want_imps.iter().map(|&(a, p)| (a.to_string(), p.to_string())).collect();
    assert_eq!(imps, want_imps);
}

/// TestParseGo_DeclEndLine: a type, const or var declaration ends on its own
/// last line, not on the line after it.
#[test]
fn parse_go_decl_end_line() {
    let src = r#"package p

type A struct {
	X int
}

type T string

const (
	B T = "b"
	C T = "c"
)

var V = map[string]int{
	"a": 1,
}
"#;
    let r = parse_go(src.as_bytes());
    let got: Vec<(String, i64, i64)> = r.symbols.iter().map(|x| (s(&x.name), x.start_line, x.end_line)).collect();
    let want = [("A", 3, 5), ("T", 7, 7), ("B", 10, 10), ("C", 11, 11), ("V", 14, 16)];
    let want: Vec<(String, i64, i64)> = want.iter().map(|&(n, a, b)| (n.to_string(), a, b)).collect();
    assert_eq!(got, want);
}
