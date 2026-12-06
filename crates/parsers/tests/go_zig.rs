//! Port of internal/codeindex/ondemand/parse_zig_test.go: Zig parser raw results.
mod bsupport;
use bsupport::*;
use parsers::zig::parse_zig;

#[test]
fn parse_zig_fixture() {
    let src = r#"// Zig fixture

const std = @import("std");
const mem = @import("mem.zig");

// Top-level struct
const Point = struct {
    x: f64,
    y: f64,

    pub fn distance(self: Point) f64 {
        return @sqrt(self.x * self.x + self.y * self.y);
    }
};

// Enum
const Color = enum {
    red,
    green,
    blue,
};

// Union
const Value = union(enum) {
    int: i64,
    float: f64,
};

// Error set
const ParseError = error {
    InvalidInput,
    Overflow,
};

// Constant
const max_size: usize = 1024;

// Top-level functions
pub fn add(a: i32, b: i32) i32 {
    return a + b;
}

fn internal(x: u8) bool {
    return x > 0;
}

// Test block
test "add works" {
    const result = add(1, 2);
    _ = result;
}

test "internal check" {
    _ = internal(5);
}

// String with fake symbol
const fake_str = "fn FakeFunc() void {}";
"#;
    let r = parse_zig(src.as_bytes());
    assert_types_names(
        &r.symbols,
        &[
            ("constant", "std"),
            ("constant", "mem"),
            ("struct", "Point"),
            ("function", "distance"),
            ("enum", "Color"),
            ("type", "Value"),
            ("type", "ParseError"),
            ("constant", "max_size"),
            ("function", "add"),
            ("function", "internal"),
            ("function", "add works"),
            ("function", "internal check"),
            ("constant", "fake_str"),
        ],
    );
    assert_none_named(&r.symbols, &["FakeFunc"]);
    assert_eq!(paths(r.imports.iter().map(|i| &i.path)), ["std", "mem.zig"]);
    for x in &r.symbols {
        assert!(x.end_line != 0, "{} ({}) has EndLine=0", s(&x.name), x.typ);
    }
}

#[test]
fn parse_zig_pub_fn() {
    let src = "pub fn greet(name: []const u8) void {
    _ = name;
}

fn private() u32 {
    return 42;
}
";
    let r = parse_zig(src.as_bytes());
    assert_types_names(&r.symbols, &[("function", "greet"), ("function", "private")]);
}

#[test]
fn parse_zig_imports() {
    let src = r#"const std = @import("std");
const fs = @import("std").fs;
const zlib = @import("zlib.zig");
"#;
    let r = parse_zig(src.as_bytes());
    let found = paths(r.imports.iter().map(|i| &i.path));
    assert!(found.iter().any(|p| p == "std"), "missing import std: {found:?}");
    assert!(found.iter().any(|p| p == "zlib.zig"), "missing import zlib.zig: {found:?}");
}

#[test]
fn parse_zig_nested_fn_not_recorded() {
    let src = "pub fn outer() void {
    const inner = fn() void {};
    _ = inner;
}
";
    let r = parse_zig(src.as_bytes());
    let names: Vec<String> = r.symbols.iter().map(|x| s(&x.name)).collect();
    assert_eq!(names, ["outer"]);
}
