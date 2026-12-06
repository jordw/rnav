//! Port of internal/codeindex/ondemand/parse_rust_test.go: Rust parser raw results.
mod bsupport;
use bsupport::*;
use parsers::rust::parse_rust;

#[test]
fn parse_rust_fixture() {
    let src = r##"// test.rs
use std::collections::HashMap;
use std::io::{self, Read, Write};
use crate::utils::*;

/// Doc comment with fn fake() inside
/* block comment with struct Fake {} */

pub struct Widget<T: Clone> {
    name: String,
    items: Vec<T>,
}

pub struct Point(f64, f64);

pub enum Color {
    Red,
    Green,
    Blue,
    Custom(u8, u8, u8),
}

pub trait Drawable {
    fn draw(&self);
    fn bounds(&self) -> (f64, f64);
}

impl<T: Clone> Widget<T> {
    pub fn new(name: String) -> Self {
        Widget { name, items: Vec::new() }
    }

    pub fn add(&mut self, item: T) {
        self.items.push(item);
    }

    pub async fn fetch(&self) -> Result<(), io::Error> {
        Ok(())
    }
}

impl Drawable for Widget<String> {
    fn draw(&self) {
        let s = "fn fake_in_string()";
        let r = r#"struct Fake {}"#;
        println!("{}", s);
    }

    fn bounds(&self) -> (f64, f64) {
        (0.0, 0.0)
    }
}

pub const MAX_SIZE: usize = 1024;

pub static GLOBAL: &str = "hello";

pub type WidgetId = u64;

pub mod submodule {
    pub fn helper() -> bool {
        true
    }
}

mod external;

macro_rules! my_macro {
    ($x:expr) => { $x * 2 };
}

pub unsafe fn dangerous() {}
pub const fn compile_time() -> i32 { 42 }

// where clause — parseFn skips the where clause as part of the return-type scan
fn complex<T>(x: T) -> T where T: Clone + std::fmt::Debug { x }

// associated type in trait — type alias inside trait body is recorded as "type" symbol
trait HasOutput {
    type Output;
    fn produce(&self) -> Self::Output;
}

// #[cfg(test)] attribute on mod — attribute is consumed by handleAttribute,
// then mod body is parsed normally; symbols inside are found
#[cfg(test)]
mod tests {
    fn test_helper() {}
}
"##;
    let r = parse_rust(src.as_bytes());
    assert_types_names(
        &r.symbols,
        &[
            ("struct", "Widget"),
            ("struct", "Point"),
            ("type", "Color"),
            ("interface", "Drawable"),
            ("function", "draw"),
            ("function", "bounds"),
            ("impl", "Widget"),
            ("function", "new"),
            ("function", "add"),
            ("function", "fetch"),
            ("impl", "Widget"),
            ("function", "draw"),
            ("function", "bounds"),
            ("constant", "MAX_SIZE"),
            ("variable", "GLOBAL"),
            ("type", "WidgetId"),
            ("class", "submodule"),
            ("function", "helper"),
            ("class", "external"),
            ("macro", "my_macro"),
            ("function", "dangerous"),
            ("function", "compile_time"),
            ("function", "complex"),
            ("interface", "HasOutput"),
            ("type", "Output"),
            ("function", "produce"),
            ("class", "tests"),
            ("function", "test_helper"),
        ],
    );
    assert_none_named(&r.symbols, &["fake", "Fake", "fake_in_string"]);
    assert_eq!(
        paths(r.imports.iter().map(|i| &i.path)),
        ["std::collections::HashMap", "std::io::", "crate::utils::*", "mod:external"]
    );
}
