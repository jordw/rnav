//! Port of internal/codeindex/ondemand/parse_kotlin_test.go: Kotlin parser raw results.
mod bsupport;
use bsupport::*;
use parsers::kotlin::parse_kotlin;

#[test]
fn parse_kotlin_fixture() {
    let src = r#"package com.example.app

import kotlin.collections.List
import kotlin.collections.Map
import java.io.File as JFile

// class Fake — should not match
/* class AlsoFake */

@SomeAnnotation
data class Widget<T : Comparable<T>>(
    val name: String,
    val value: Int
) : Serializable {

    fun doSomething(x: Int, y: Int) {
        val s = "class Fake { fun trap() }"
        println(s)
        val tmpl = "Hello $name world ${x + y}"
        println(tmpl)
    }

    override fun toString(): String = name

    companion object {
        fun create(name: String): Widget<String> = Widget(name, 0)
    }

    interface Callback {
        fun onEvent(event: String)
    }

    enum class Status {
        ACTIVE, INACTIVE;

        fun label(): String = name.lowercase()
    }

    private class Inner {
        fun helper() {}
    }

    sealed class Result {
        data class Success(val data: String) : Result()
        data class Failure(val error: String) : Result()
    }

    // suspend function
    suspend fun fetch(): String {
        return ""
    }
}

// Top-level function
fun topLevel(x: Int): Int = x * 2

// Extension function
fun String.shout(): String = uppercase()

// Standalone object declaration
object Singleton {
    fun instance() = this
}

// Type alias — recorded as a "type" symbol
typealias StringList = List<String>

// Infix extension function
infix fun Int.plus(other: Int) = this + other
"#;
    let r = parse_kotlin(src.as_bytes());
    assert_types_names(
        &r.symbols,
        &[
            ("class", "Widget"),
            ("field", "name"),
            ("field", "value"),
            ("function", "doSomething"),
            ("function", "toString"),
            ("class", "Companion"),
            ("function", "create"),
            ("interface", "Callback"),
            ("function", "onEvent"),
            ("class", "Status"),
            ("function", "label"),
            ("class", "Inner"),
            ("function", "helper"),
            ("class", "Result"),
            ("class", "Success"),
            ("field", "data"),
            ("class", "Failure"),
            ("field", "error"),
            ("function", "fetch"),
            ("function", "topLevel"),
            ("function", "shout"),
            ("class", "Singleton"),
            ("function", "instance"),
            ("type", "StringList"),
            ("function", "plus"),
        ],
    );
    assert_none_named(&r.symbols, &["Fake", "AlsoFake", "trap"]);
    assert_eq!(
        paths(r.imports.iter().map(|i| &i.path)),
        ["kotlin.collections.List", "kotlin.collections.Map", "java.io.File"]
    );
}

#[test]
fn parse_kotlin_raw_string() {
    let src = r#"package test

fun example(): String {
    val raw = """
        class FakeInString {
            fun trapFun() {}
        }
    """
    return raw
}
"#;
    let r = parse_kotlin(src.as_bytes());
    assert_none_named(&r.symbols, &["FakeInString", "trapFun"]);
    assert!(find(&r.symbols, "example").is_some(), "{}", dump(&r.symbols));
}

#[test]
fn parse_kotlin_sealed_interface() {
    let src = r#"package test

sealed interface Shape {
    data class Circle(val radius: Double) : Shape
    data class Rectangle(val w: Double, val h: Double) : Shape
}
"#;
    let r = parse_kotlin(src.as_bytes());
    for n in ["Shape", "Circle", "Rectangle"] {
        assert_eq!(type_of(&r.symbols, n), "class", "{n}\n{}", dump(&r.symbols));
    }
}
