//! Port of internal/codeindex/ondemand/parse_cpp_test.go: the C/C++ parser's
//! raw result (cpp::parse_cpp).

mod go_common;

use go_common::{assert_syms, s};
use parsers::cpp::parse_cpp;
use std::collections::HashMap;

/// TestParseCpp_Fixture: namespaces, classes, members, enums, typedefs,
/// templates, raw strings, and the documented gaps (operator+ skipped, friend
/// declarations recorded as methods).
#[test]
fn parse_cpp_fixture() {
    let src = r#"// test.cpp
#include <iostream>
#include "myheader.h"

#define MACRO(x) x * 2
// class Fake — should not match inside comment

namespace outer {
namespace inner {

class Base {
public:
    virtual ~Base() {}
    virtual void method() = 0;
};

class Widget : public Base {
public:
    Widget(int x) : value_(x) {}

    void method() override {
        std::cout << "hello" << std::endl;
    }

    static int count() { return 0; }

    int getValue() const noexcept;

    // operator overloading — known gap: operator keyword causes parser to skip
    // the declaration via skipOperatorName(); no symbol is recorded
    Widget operator+(const Widget& other) const { return *this; }

    // friend declaration — friend is treated as modifier; helperFunc is
    // recorded as a method symbol (known limitation: should be excluded)
    friend void helperFunc(Widget& w);

    // constexpr function inside class — constexpr is a modifier keyword
    constexpr int square(int x) { return x * x; }

private:
    int value_;
};

// multiple inheritance — colon and base list skipped until {
class Multi : public Base, public Interface {
public:
    void multiMethod() {}
};

// forward declaration — no { so recorded as class with EndLine set, no body
class Forward;

template<typename T>
class Container {
public:
    void add(const T& item) {}
    T get(int index) const { return T(); }
};

struct Point {
    double x, y;
};

enum Color { Red, Green, Blue };

enum class Direction : int {
    North = 0,
    South,
    East,
    West
};

using IntVec = std::vector<int>;

typedef void (*Callback)(int, int);

int freeFunction(int a, int b) {
    return a + b;
}

template<typename T>
T genericFunc(T a, T b) {
    return a + b;
}

// constexpr free function
constexpr int squareFree(int x) { return x * x; }

// C++17 nested namespace shorthand
namespace outer::middle::inner { }

const char* rawStr = R"delim(
    this has "quotes" and
    class Fake inside
)delim";

// struct used as return type — should NOT create a struct symbol
struct task_struct *fork_idle(int cpu) {
    struct task_struct *task;
    return task;
}

// struct used as variable declaration
struct rq *rq = get_rq(cpu);

} // namespace inner
} // namespace outer
"#;
    let r = parse_cpp(src.as_bytes());
    let want: &[(&str, &str)] = &[
        ("constant", "MACRO"), // function-like macro
        ("namespace", "outer"),
        ("namespace", "inner"),
        ("class", "Base"),
        ("method", "~Base"),
        ("method", "method"),
        ("class", "Widget"),
        ("method", "Widget"),
        ("method", "method"),
        ("method", "count"),
        ("method", "getValue"),
        // operator+ is a known gap: no symbol recorded.
        ("method", "helperFunc"), // friend is a modifier
        ("method", "square"),     // constexpr is a modifier
        ("field", "value_"),
        ("class", "Multi"), // base list skipped until {
        ("method", "multiMethod"),
        ("class", "Forward"), // forward declaration
        ("class", "Container"),
        ("method", "add"),
        ("method", "get"),
        ("struct", "Point"),
        ("field", "x"), // first field of a multi-decl
        ("enum", "Color"),
        ("constant", "Red"),
        ("constant", "Green"),
        ("constant", "Blue"),
        ("enum", "Direction"),
        ("constant", "North"),
        ("constant", "South"),
        ("constant", "East"),
        ("constant", "West"),
        ("type", "IntVec"),
        ("type", "Callback"), // name taken from inside (*name)
        ("function", "freeFunction"),
        ("function", "genericFunc"),
        ("function", "squareFree"),
        ("namespace", "outer::middle::inner"), // C++17 nested namespace shorthand
        ("variable", "rawStr"),
        ("function", "fork_idle"), // struct return type, not a struct definition
    ];
    assert_syms(r.symbols.iter().map(|x| (x.typ, &x.name[..])), want);

    for x in &r.symbols {
        let n = s(&x.name);
        assert!(
            !(n == "Fake" || n == "task_struct" || (n == "rq" && x.typ == "struct")),
            "spurious symbol {} {n}",
            x.typ
        );
    }

    // Enum values carry the enum's index as parent; the #define has none.
    let want_parent: HashMap<&str, &str> = [
        ("Red", "Color"),
        ("Green", "Color"),
        ("Blue", "Color"),
        ("North", "Direction"),
        ("South", "Direction"),
        ("East", "Direction"),
        ("West", "Direction"),
        ("MACRO", ""),
    ]
    .into_iter()
    .collect();
    for x in r.symbols.iter().filter(|x| x.typ == "constant") {
        let n = s(&x.name);
        let wp = *want_parent.get(n.as_str()).unwrap_or_else(|| panic!("unexpected constant {n}"));
        if wp.is_empty() {
            assert_eq!(x.parent, -1, "constant {n} should be top-level");
            continue;
        }
        assert!(
            x.parent >= 0 && (x.parent as usize) < r.symbols.len(),
            "constant {n}: parent {} out of range",
            x.parent
        );
        assert_eq!(s(&r.symbols[x.parent as usize].name), wp, "constant {n} parent");
    }

    let imps: Vec<String> = r.imports.iter().map(|i| s(&i.path)).collect();
    assert_eq!(imps, ["iostream", "myheader.h"]);
}
