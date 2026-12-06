//! Ports of internal/codeindex/ondemand/parse_python_test.go: the Python
//! parser's raw result (python::parse_python).

mod go_common;

use go_common::{assert_syms, s};
use parsers::python::parse_python;

/// TestParsePython_Fixture: decorators, nested defs and classes, async defs,
/// soft keywords (match/case) and strings/docstrings that look like code.
#[test]
fn parse_python_fixture() {
    let src = r#"# header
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
"#;
    let r = parse_python(src.as_bytes());
    let want: &[(&str, &str)] = &[
        // Module-level scalar constant: extracted as a variable.
        ("variable", "TOP"),
        ("function", "free_function"),
        ("function", "async_func"),
        ("class", "Widget"),
        ("method", "__init__"),
        ("method", "method"),
        ("method", "static_method"),
        ("method", "cls_method"),
        ("class", "Child"),
        ("method", "override"),
        ("method", "nested_helper"),
        ("function", "outer"),
        ("method", "inner"),
        ("class", "Container"),
        // @property: the decorator is skipped, the method recorded normally.
        ("method", "value"),
        // Nested class, with Container as parent.
        ("class", "Inner"),
        ("method", "inner_method"),
        // match/case produce no symbols.
        ("function", "with_match"),
    ];
    assert_syms(r.symbols.iter().map(|x| (x.typ, &x.name[..])), want);
    // String and docstring contents produce no symbols.
    assert!(r.symbols.iter().all(|x| x.name != b"Fake" && x.name != b"trap"));

    let paths: Vec<String> = r.imports.iter().map(|i| s(&i.path)).collect();
    assert_eq!(paths, ["os", "sys", "collections.abc", "typing", ".", "..pkg.sub"]);
}

/// TestParsePython_MalformedDef: a `def`/`class` keyword not followed by a
/// valid identifier bails rather than emitting an empty-named symbol.
#[test]
fn parse_python_malformed_def() {
    for src in ["def ", "def 123():\n", "class ", "class :\n", "def"] {
        let r = parse_python(src.as_bytes());
        for x in &r.symbols {
            assert!(!x.name.is_empty(), "src {src:?}: produced an empty-named symbol ({} L{})", x.typ, x.start_line);
        }
    }
}

/// TestParsePython_TypeAlias: PEP 695 `type` statements are type symbols
/// spanning the statement; `type` used as a name stays an assignment or a call.
#[test]
fn parse_python_type_alias() {
    let src = r#"type Tier = Literal["basic", "gold"]
type Msg = (
    RequestVote
    | Vote
)
type Pair[K, V] = tuple[K, V]
type = 3
class C:
    type Inner = int
type(x)
"#;
    let r = parse_python(src.as_bytes());
    let got: Vec<(&str, String, i64, i64, i64)> =
        r.symbols.iter().map(|x| (x.typ, s(&x.name), x.start_line, x.end_line, x.parent)).collect();
    let want = [
        ("type", "Tier", 1, 1, -1),
        ("type", "Msg", 2, 5, -1),
        ("type", "Pair", 6, 6, -1),
        ("variable", "type", 7, 7, -1),
        ("class", "C", 8, 9, -1),
        ("type", "Inner", 9, 9, 4),
    ];
    let want: Vec<(&str, String, i64, i64, i64)> =
        want.iter().map(|&(t, n, a, b, p)| (t, n.to_string(), a, b, p)).collect();
    assert_eq!(got, want);
}

/// TestParsePython_EndLineTrailing: a def or class ends on its last line of
/// code; trailing blank and comment-only lines are not part of it.
#[test]
fn parse_python_end_line_trailing() {
    let src = r#"class A:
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
"#;
    let r = parse_python(src.as_bytes());
    let got: Vec<(String, i64, i64)> = r.symbols.iter().map(|x| (s(&x.name), x.start_line, x.end_line)).collect();
    let want = [("A", 1, 5), ("m", 4, 5), ("f", 10, 14), ("g", 16, 17)];
    let want: Vec<(String, i64, i64)> = want.iter().map(|&(n, a, b)| (n.to_string(), a, b)).collect();
    assert_eq!(got, want);
}
