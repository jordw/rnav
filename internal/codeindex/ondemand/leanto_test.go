package ondemand

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
	"unicode"
)

// TestLeantoCrossLanguage checks the outlines of one program compiled by
// leanto into six languages (testdata/leanto, see its README). The expected
// API comes from the Lean sources (testdata/leanto/expected.json, written by
// gen_expected.py from lean/*.lean), never from rnav's own output: every
// @[leanto] structure, inductive and def must show up in each language's
// outline under that language's naming convention, with a fitting kind, in
// the right scope (top level, or the module's class/module, or the
// inductive's interface/module for a constructor), and on a line that
// names it.
//
// What each language emits for a Lean declaration is encoded per language in
// leantoLangs below; where a parser deliberately records no symbol (Go, Rust,
// TypeScript and Python struct fields; Rust enum variants; Java enum
// constants) the language says so explicitly instead of the test skipping it.
func TestLeantoCrossLanguage(t *testing.T) {
	raw, err := os.ReadFile("testdata/leanto/expected.json")
	if err != nil {
		t.Fatal(err)
	}
	var modules map[string]leantoModule
	if err := json.Unmarshal(raw, &modules); err != nil {
		t.Fatal(err)
	}
	names := make([]string, 0, len(modules))
	for m := range modules {
		names = append(names, m)
	}
	sort.Strings(names)

	for _, lang := range leantoLangs {
		t.Run(lang.dir, func(t *testing.T) {
			for _, mod := range names {
				path := filepath.Join("testdata/leanto", lang.dir, mod+lang.ext)
				src, err := os.ReadFile(path)
				if err != nil {
					t.Fatalf("%s: %v", mod, err)
				}
				syms := Parse(path, src)
				for _, miss := range leantoMissing(lang, mod, modules[mod], src, syms) {
					t.Errorf("%s/%s: %s", lang.dir, mod, miss)
				}
			}
		})
	}
}

// TestLeantoSpans checks every symbol of the corpus, not just the Lean API,
// for span sanity: it starts on a line that names it, a child lies inside its
// parent, and a multi-line symbol ends on its closing line (`}` / `)` / `;`
// for brace languages, `end` for Ruby, the last line of code for Python
// rather than the blank or comment lines after it).
func TestLeantoSpans(t *testing.T) {
	paths, err := filepath.Glob("testdata/leanto/*/*")
	if err != nil {
		t.Fatal(err)
	}
	for _, path := range paths {
		lang := filepath.Base(filepath.Dir(path))
		if lang == "lean" || filepath.Dir(path) == "testdata/leanto" {
			continue
		}
		src, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		lines := strings.Split(string(src), "\n")
		syms := Parse(path, src)
		for _, s := range syms {
			start, end := int(s.StartLine), int(s.EndLine)
			if start < 1 || end < start || end > len(lines) || !strings.Contains(lines[start-1], s.Name) {
				t.Errorf("%s: %s %s L%d-%d: does not start on a line naming it", path, s.Type, s.Name, start, end)
				continue
			}
			if s.ParentIndex >= 0 {
				p := syms[s.ParentIndex]
				if start < int(p.StartLine) || end > int(p.EndLine) {
					t.Errorf("%s: %s %s L%d-%d outside its parent %s L%d-%d", path, s.Type, s.Name, start, end, p.Name, p.StartLine, p.EndLine)
				}
			}
			if end == start || s.Type == "field" {
				continue
			}
			last := strings.TrimSpace(lines[end-1])
			var ok bool
			switch lang {
			case "rb":
				ok = strings.HasSuffix(last, "end")
			case "py":
				ok = last != "" && !strings.HasPrefix(last, "#")
			default:
				ok = strings.HasSuffix(last, "}") || strings.HasSuffix(last, ";") || strings.HasSuffix(last, ")")
			}
			if !ok {
				t.Errorf("%s: %s %s L%d-%d ends on %q", path, s.Type, s.Name, start, end, last)
			}
		}
	}
}

type leantoModule struct {
	Types []struct {
		Name   string   `json:"name"`
		Kind   string   `json:"kind"` // structure | inductive
		Fields []string `json:"fields"`
		Ctors  []struct {
			Name string   `json:"name"`
			Args []string `json:"args"`
		} `json:"ctors"`
		Enum bool `json:"enum"` // inductive whose constructors take no arguments
	} `json:"types"`
	Functions []struct {
		Name        string `json:"name"`
		Private     bool   `json:"private"`
		LeanPrivate bool   `json:"lean_private"`
	} `json:"functions"`
}

// leantoLang says how leanto renders Lean declarations in one language.
type leantoLang struct {
	dir, ext string
	// fn renders a Lean def name (dotted, camelCase parts); private is
	// true for @[leanto private] defs.
	fn func(lean string, private bool) string
	// field renders a structure field name.
	field func(string) string
	// Symbol kinds accepted for a type and for a function.
	typeKinds, fnKinds []string
	// structFields: structure fields are recorded as "field" symbols.
	structFields bool
	// ctorType: constructors of a non-enum inductive become types of
	// their own, named by ctorType(type, ctor); nil when they do not
	// (TypeScript unions, Rust enum variants).
	ctorType func(typ, ctor string) string
	// enumCtor: constructors of an enum-like inductive become symbols
	// (Go constants); nil when they do not.
	enumCtor func(typ, ctor string) string
	// ctorFields: constructor arguments are recorded as "field" symbols
	// of the constructor type.
	ctorFields bool
	// scope gives the expected parent index of a declaration: owner is ""
	// for a module-level declaration, or the inductive a constructor type
	// belongs to. nil: every declaration is top level (-1).
	scope func(syms []SymbolInfo, mod, owner string) int
}

// leantoNested is the scope of languages that wrap a module in a type
// (Java's final class, Ruby's module) and nest constructor types in the
// inductive's type (Java's sealed interface, Ruby's module).
func leantoNested(syms []SymbolInfo, mod, owner string) int {
	find := func(name string, parent int, top bool) int {
		for i, s := range syms {
			if s.Name == name && (s.Type == "class" || s.Type == "interface") &&
				(s.ParentIndex == parent || top && parent < 0) {
				return i
			}
		}
		return -1
	}
	m := -1
	for i, s := range syms {
		if s.Name == mod && s.Type == "class" {
			m = i
			break
		}
	}
	if owner == "" || m < 0 {
		return m
	}
	return find(owner, m, false)
}

var leantoLangs = []leantoLang{
	{
		// Go: exported PascalCase; @[leanto private] unexported. Struct
		// fields are not symbols (parse_go.go). Inductives: an interface
		// plus one struct per constructor; enums: a string type plus
		// constants.
		dir: "go", ext: ".go",
		fn: func(n string, private bool) string {
			s := leantoJoin(n, upperFirst, "")
			if private {
				return lowerFirst(s)
			}
			return s
		},
		typeKinds:  []string{"struct", "type", "interface"},
		fnKinds:    []string{"function"},
		ctorType:   func(typ, c string) string { return typ + upperFirst(c) },
		enumCtor:   func(typ, c string) string { return typ + upperFirst(c) },
		ctorFields: false,
	},
	{
		// Java: one final class per module holding records, enums and
		// sealed interfaces of records; defs are static methods named
		// Type_method. Record components are the fields.
		dir: "java", ext: ".java",
		fn:           func(n string, _ bool) string { return strings.ReplaceAll(n, ".", "_") },
		field:        func(s string) string { return s },
		typeKinds:    []string{"class", "enum", "interface"},
		fnKinds:      []string{"method"},
		structFields: true,
		ctorType:     func(_, c string) string { return upperFirst(c) },
		ctorFields:   true,
		scope:        leantoNested,
	},
	{
		// Python: snake_case defs, _-prefixed when private; frozen
		// dataclasses for structures and constructors, `type X = ...`
		// aliases for inductives. Class attributes are not symbols.
		dir: "py", ext: ".py",
		fn: func(n string, private bool) string {
			s := leantoJoin(n, snake, "_")
			if private {
				return "_" + s
			}
			return s
		},
		typeKinds: []string{"class", "type"},
		fnKinds:   []string{"function"},
		ctorType:  func(_, c string) string { return upperFirst(c) },
	},
	{
		// Ruby: module_function defs in snake_case; structures and
		// constructors are `X = ::Data.define(:a, :b)` constants (whose
		// members, like attr_accessor's, are fields), inductives a module
		// or a frozen symbol array.
		dir: "rb", ext: ".rb",
		fn:           func(n string, _ bool) string { return leantoJoin(n, snake, "_") },
		field:        snake,
		typeKinds:    []string{"constant", "class"},
		fnKinds:      []string{"method"},
		structFields: true,
		ctorType:     func(_, c string) string { return upperFirst(c) },
		ctorFields:   true,
		scope:        leantoNested,
	},
	{
		// Rust: snake_case fns; structs and enums. Struct fields and enum
		// variants are not symbols (parse_rust.go).
		dir: "rs", ext: ".rs",
		fn:        func(n string, _ bool) string { return leantoJoin(n, snake, "_") },
		typeKinds: []string{"struct", "type", "enum"},
		fnKinds:   []string{"function"},
	},
	{
		// TypeScript: interfaces for structures, union type aliases for
		// inductives (constructors are not types); defs are functions
		// named Type_method. Interface members are not symbols.
		dir: "ts", ext: ".ts",
		fn:        func(n string, _ bool) string { return strings.ReplaceAll(n, ".", "_") },
		typeKinds: []string{"interface", "type", "class"},
		fnKinds:   []string{"function"},
	},
}

// leantoMissing lists the expected declarations of mod that syms lacks, or
// has in the wrong scope or on a line that does not name it.
func leantoMissing(lang leantoLang, modName string, mod leantoModule, src []byte, syms []SymbolInfo) []string {
	var out []string
	lines := strings.Split(string(src), "\n")
	scope := func(owner string) int {
		if lang.scope == nil {
			return -1
		}
		return lang.scope(syms, modName, owner)
	}
	// find returns the symbol named name (or name_, a keyword escape such
	// as Ruby's send_) of one of kinds, -1 if there is none. A symbol
	// found in another scope than owner's, or on a line without its name,
	// is reported.
	find := func(name string, kinds []string, owner string) int {
		for i, s := range syms {
			if s.Name != name && s.Name != name+"_" {
				continue
			}
			for _, k := range kinds {
				if s.Type != k {
					continue
				}
				if want := scope(owner); s.ParentIndex != want {
					got := "top level"
					if s.ParentIndex >= 0 {
						got = syms[s.ParentIndex].Name
					}
					out = append(out, fmt.Sprintf("%s %s: parent %s, want index %d", k, s.Name, got, want))
				}
				if n := int(s.StartLine); n < 1 || n > len(lines) || !strings.Contains(lines[n-1], s.Name) ||
					s.EndLine < s.StartLine {
					out = append(out, fmt.Sprintf("%s %s: span L%d-%d does not start at its name", k, s.Name, s.StartLine, s.EndLine))
				}
				return i
			}
		}
		return -1
	}
	findSuffix := func(suffix string, kinds []string) bool {
		for _, s := range syms {
			if strings.HasSuffix(s.Name, suffix) {
				for _, k := range kinds {
					if s.Type == k {
						return true
					}
				}
			}
		}
		return false
	}
	hasField := func(parent int, name string) bool {
		for _, s := range syms {
			if s.Type == "field" && s.ParentIndex == parent && s.Name == name {
				return true
			}
		}
		return false
	}
	fields := func(parent int, what string, names []string) {
		for _, f := range names {
			if !hasField(parent, lang.field(f)) {
				out = append(out, fmt.Sprintf("field %s.%s", what, lang.field(f)))
			}
		}
	}

	for _, ty := range mod.Types {
		idx := find(ty.Name, lang.typeKinds, "")
		if idx < 0 {
			out = append(out, fmt.Sprintf("type %s (%s)", ty.Name, ty.Kind))
		}
		switch {
		case ty.Kind == "structure":
			if lang.structFields && idx >= 0 {
				fields(idx, ty.Name, ty.Fields)
			}
		case ty.Enum:
			if lang.enumCtor != nil {
				for _, c := range ty.Ctors {
					if n := lang.enumCtor(ty.Name, c.Name); find(n, []string{"constant"}, "") < 0 {
						out = append(out, fmt.Sprintf("constant %s", n))
					}
				}
			}
		default:
			if lang.ctorType == nil {
				continue
			}
			for _, c := range ty.Ctors {
				n := lang.ctorType(ty.Name, c.Name)
				ci := find(n, lang.typeKinds, ty.Name)
				if ci < 0 {
					out = append(out, fmt.Sprintf("constructor type %s", n))
					continue
				}
				if lang.ctorFields {
					fields(ci, n, c.Args)
				}
			}
		}
	}
	for _, fn := range mod.Functions {
		n := lang.fn(fn.Name, fn.Private)
		if fn.LeanPrivate {
			// `private def` names are mangled (_private_<Module>_0_..._label).
			if !findSuffix(lang.fn(fn.Name, false), lang.fnKinds) &&
				!findSuffix(upperFirst(lang.fn(fn.Name, false)), lang.fnKinds) {
				out = append(out, fmt.Sprintf("private function *%s", n))
			}
			continue
		}
		if find(n, lang.fnKinds, "") < 0 {
			out = append(out, fmt.Sprintf("function %s", n))
		}
	}
	return out
}

// leantoJoin renders a dotted Lean name part by part, joined by sep.
func leantoJoin(name string, part func(string) string, sep string) string {
	ps := strings.Split(name, ".")
	for i, p := range ps {
		ps[i] = part(p)
	}
	return strings.Join(ps, sep)
}

func upperFirst(s string) string {
	if s == "" {
		return s
	}
	r := []rune(s)
	r[0] = unicode.ToUpper(r[0])
	return string(r)
}

func lowerFirst(s string) string {
	if s == "" {
		return s
	}
	r := []rune(s)
	r[0] = unicode.ToLower(r[0])
	return string(r)
}

// snake: camelCase / PascalCase to snake_case, acronyms kept together
// (ORSet -> or_set, luhnDouble -> luhn_double, fnv1a -> fnv1a).
func snake(s string) string {
	r := []rune(s)
	var b strings.Builder
	for i, c := range r {
		if unicode.IsUpper(c) {
			prevLower := i > 0 && (unicode.IsLower(r[i-1]) || unicode.IsDigit(r[i-1]))
			acronymEnd := i > 0 && unicode.IsUpper(r[i-1]) && i+1 < len(r) && unicode.IsLower(r[i+1])
			if prevLower || acronymEnd {
				b.WriteByte('_')
			}
			b.WriteRune(unicode.ToLower(c))
			continue
		}
		b.WriteRune(c)
	}
	return b.String()
}
