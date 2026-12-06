//! Port of internal/codeindex/ondemand/parse_scala_test.go: Scala parser raw results.
mod bsupport;
use bsupport::*;
use parsers::scala::parse_scala;

#[test]
fn parse_scala_fixture() {
    let src = r#"package com.example

import scala.collection.mutable
import scala.util.{Try, Success, Failure}

// class Fake — should not match
/* trait AlsoFake */

sealed trait Result[+T] {
  def isSuccess: Boolean
}

case class Success[T](value: T) extends Result[T] {
  def isSuccess: Boolean = true
  def get: T = value
}

case object Empty extends Result[Nothing] {
  def isSuccess: Boolean = false
}

abstract class Base {
  def abstractMethod: String
}

class Widget[T](name: String) extends Base with Result[T] {
  override def abstractMethod: String = name

  def process(items: List[T]): Unit = {
    val s = "def fake() class Fake"
    println(s)
  }

  def isSuccess: Boolean = false
}

object Widget {
  def apply[T](name: String): Widget[T] = new Widget[T](name)
}

trait Serializable {
  def serialize(): Array[Byte]
}

type Callback = String => Unit

def freeFunction(x: Int): Int = x + 1
"#;
    let r = parse_scala(src.as_bytes());
    assert_types_names(
        &r.symbols,
        &[
            ("interface", "Result"),
            ("function", "isSuccess"),
            ("class", "Success"),
            ("function", "isSuccess"),
            ("function", "get"),
            ("class", "Empty"),
            ("function", "isSuccess"),
            ("class", "Base"),
            ("function", "abstractMethod"),
            ("class", "Widget"),
            ("function", "abstractMethod"),
            ("function", "process"),
            ("function", "isSuccess"),
            ("class", "Widget"),
            ("function", "apply"),
            ("interface", "Serializable"),
            ("function", "serialize"),
            ("type", "Callback"),
            ("function", "freeFunction"),
        ],
    );
    assert_none_named(&r.symbols, &["Fake", "AlsoFake", "fake"]);
    // Go checks at least two imports and only a prefix of each.
    assert!(r.imports.len() >= 2, "got {} imports", r.imports.len());
    for (imp, w) in r.imports.iter().zip(["scala.collection.mutable", "scala.util."]) {
        assert!(imp.path.starts_with(w.as_bytes()), "import {:?}, want prefix {w}", s(&imp.path));
    }
}
