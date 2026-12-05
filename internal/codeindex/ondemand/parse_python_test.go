package ondemand

import "testing"

func TestParsePython_Fixture(t *testing.T) {
	src := []byte(`# header
"""module docstring
with class Fake and def trap inside
"""

import os
import sys as system
import collections.abc
from typing import List, Dict, Optional
from . import local_mod
from ..pkg.sub import util

TOP = 1

def free_function(x, y=1):
    """docstring with def inside"""
    return x + y

async def async_func(url: str) -> str:
    return await fetch(url)

class Widget:
    DEFAULT = 42
    
    def __init__(self, name):
        self.name = name
    
    def method(self, y):
        s = "class Fake:"  # string containing class
        r = r'def trap():'  # raw string
        f = f"hello {name}"
        return s + r
    
    @staticmethod
    def static_method(x):
        return x
    
    @classmethod
    async def cls_method(cls):
        pass

class Child(Widget, metaclass=Meta):
    def override(self):
        def nested_helper():
            return 1
        return nested_helper()

def outer():
    def inner():
        pass
    return inner

class Container:
    # @property decorator — the decorator line is skipped and the def is
    # recorded as a method under its declared name.
    @property
    def value(self):
        return self._value

    # Nested class inside a class — recorded as a class with Container as
    # parent.
    class Inner:
        def inner_method(self):
            pass

def with_match(x):
    # match/case statement (Python 3.10+) — negative test. 'match' and
    # 'case' are soft keywords in Python; the parser must not produce
    # symbols for them or for identifiers in case patterns.
    match x:
        case 1:
            pass
        case 2:
            pass
`)
	r := ParsePython(src)
	for i, s := range r.Symbols {
		t.Logf("[%d] %-9s %-20s L%d-%d parent=%d", i, s.Type, s.Name, s.StartLine, s.EndLine, s.Parent)
	}
	for i, imp := range r.Imports {
		t.Logf("imp[%d] %s L%d", i, imp.Path, imp.Line)
	}

	want := []struct{ typ, name string }{
		// Module-level scalar constant — extracted as a variable so it can
		// be the target of rename. Class- and function-local assignments
		// remain unextracted (cluster B follow-up).
		{"variable", "TOP"},
		{"function", "free_function"},
		{"function", "async_func"},
		{"class", "Widget"},
		{"method", "__init__"},
		{"method", "method"},
		{"method", "static_method"},
		{"method", "cls_method"},
		{"class", "Child"},
		{"method", "override"},
		{"method", "nested_helper"},
		{"function", "outer"},
		{"method", "inner"},
		{"class", "Container"},
		// @property decorator: the decorator is skipped, method is recorded normally.
		{"method", "value"},
		// Nested class: recorded as a class with Container as parent.
		{"class", "Inner"},
		{"method", "inner_method"},
		// match/case: does not produce symbols (match/case are soft keywords).
		{"function", "with_match"},
	}
	if len(r.Symbols) != len(want) {
		t.Errorf("got %d symbols, want %d", len(r.Symbols), len(want))
		for i, s := range r.Symbols {
			t.Logf("  [%d] %s %q parent=%d", i, s.Type, s.Name, s.Parent)
		}
	}
	for i, w := range want {
		if i >= len(r.Symbols) {
			break
		}
		if r.Symbols[i].Type != w.typ || r.Symbols[i].Name != w.name {
			t.Errorf("symbol %d: got %s %q, want %s %q",
				i, r.Symbols[i].Type, r.Symbols[i].Name, w.typ, w.name)
		}
	}

	// String and docstring contents must not produce symbols.
	for _, s := range r.Symbols {
		if s.Name == "Fake" || s.Name == "trap" {
			t.Errorf("spurious symbol from string/docstring: %+v", s)
		}
	}

	wantPaths := []string{"os", "sys", "collections.abc", "typing", ".", "..pkg.sub"}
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

// TestParsePython_MalformedDef guards the parseDef/parseClass name guard.
// A `def`/`class` keyword not followed by a valid identifier (truncated or
// malformed source) must bail rather than emit an empty-named symbol — the
// regression a `!!EOF` typo previously turned into dead code, letting the
// scanner record `Name: ""`.
func TestParsePython_MalformedDef(t *testing.T) {
	cases := []string{
		"def ",         // EOF right after the keyword + space
		"def 123():\n", // non-identifier where a name must be
		"class ",       // EOF after class
		"class :\n",    // punctuation where a name must be
		"def",          // bare keyword, no trailing space
	}
	for _, src := range cases {
		r := ParsePython([]byte(src))
		for _, s := range r.Symbols {
			if s.Name == "" {
				t.Errorf("src %q: produced an empty-named symbol %+v", src, s)
			}
		}
	}
}

// TestParsePython_TypeAlias: PEP 695 `type` statements are type symbols
// spanning the statement; `type` used as a name stays an assignment or
// a call.
func TestParsePython_TypeAlias(t *testing.T) {
	src := []byte(`type Tier = Literal["basic", "gold"]
type Msg = (
    RequestVote
    | Vote
)
type Pair[K, V] = tuple[K, V]
type = 3
class C:
    type Inner = int
type(x)
`)
	r := ParsePython(src)
	type sym struct {
		typ, name  string
		start, end int
		parent     int
	}
	want := []sym{
		{"type", "Tier", 1, 1, -1},
		{"type", "Msg", 2, 5, -1},
		{"type", "Pair", 6, 6, -1},
		{"variable", "type", 7, 7, -1},
		{"class", "C", 8, 9, -1},
		{"type", "Inner", 9, 9, 4},
	}
	if len(r.Symbols) != len(want) {
		t.Fatalf("got %d symbols %+v, want %d", len(r.Symbols), r.Symbols, len(want))
	}
	for i, w := range want {
		s := r.Symbols[i]
		if (sym{s.Type, s.Name, s.StartLine, s.EndLine, s.Parent}) != w {
			t.Errorf("[%d] got %s %s %d-%d parent %d, want %+v", i, s.Type, s.Name, s.StartLine, s.EndLine, s.Parent, w)
		}
	}
}

// TestParsePython_EndLineTrailing: a def or class ends on its last line of
// code. Blank lines and comment-only lines before the next statement (its
// leading comments) or before EOF are not part of it; nor is the empty line
// after a final newline.
func TestParsePython_EndLineTrailing(t *testing.T) {
	src := []byte(`class A:
    x: int

    def m(self):
        return 1
        # trailing note


# Leading comment of f.
def f():
    s = """
# not a comment
"""
    return s

def g():
    pass
    # end
`)
	r := ParsePython(src)
	type span struct {
		name       string
		start, end int
	}
	want := []span{{"A", 1, 5}, {"m", 4, 5}, {"f", 10, 14}, {"g", 16, 17}}
	if len(r.Symbols) != len(want) {
		t.Fatalf("got %d symbols %+v, want %d", len(r.Symbols), r.Symbols, len(want))
	}
	for i, w := range want {
		s := r.Symbols[i]
		if (span{s.Name, s.StartLine, s.EndLine}) != w {
			t.Errorf("[%d] got %s L%d-%d, want %+v", i, s.Name, s.StartLine, s.EndLine, w)
		}
	}
}
