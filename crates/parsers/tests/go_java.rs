//! Port of internal/codeindex/ondemand/parse_java_test.go: Java parser raw results.
mod bsupport;
use bsupport::*;
use parsers::java::parse_java;

#[test]
fn parse_java_fixture() {
    let src = r#"package com.example.app;

import java.util.List;
import java.util.Map;
import static java.util.Collections.emptyList;
import java.util.*;

// class Fake — should not match
/* class AlsoFake */

public class Widget<T extends Comparable<T>> extends Base implements Serializable {

    private static final int MAX = 100;
    private String name;

    static { System.out.println("init"); }

    public Widget(String name) {
        this.name = name;
    }

    public void doSomething(int x, int y) {
        String s = "class Fake { def trap() }";
        System.out.println(s);
    }

    @Override
    public String toString() {
        return name;
    }

    public static <U> List<U> wrap(U item) {
        return List.of(item);
    }

    public abstract void abstractMethod();

    void throwsMethod() throws IOException { }

    public interface Callback {
        void onEvent(String event);
        default void defaultMethod() { System.out.println("default"); }
    }

    // @interface (annotation type declaration) — correctly recorded as symbol
    @interface MyAnnotation { String value(); }

    public enum Status {
        ACTIVE, INACTIVE;

        public String label() { return name().toLowerCase(); }
    }

    public record Point(double x, double y) {
        public double distance() {
            return Math.sqrt(x * x + y * y);
        }
    }

    private class Inner {
        void helper() {}
    }
}
"#;
    let r = parse_java(src.as_bytes());
    assert_types_names(
        &r.symbols,
        &[
            ("class", "Widget"),
            ("field", "MAX"),
            ("field", "name"),
            ("method", "Widget"),
            ("method", "doSomething"),
            ("method", "toString"),
            ("method", "wrap"),
            ("method", "abstractMethod"),
            ("method", "throwsMethod"),
            ("interface", "Callback"),
            ("method", "onEvent"),
            ("method", "defaultMethod"),
            ("interface", "MyAnnotation"),
            ("method", "value"),
            ("enum", "Status"),
            ("method", "label"),
            ("class", "Point"),
            ("field", "x"),
            ("field", "y"),
            ("method", "distance"),
            ("class", "Inner"),
            ("method", "helper"),
        ],
    );
    assert_none_named(&r.symbols, &["Fake", "AlsoFake", "trap"]);
    // static initializer blocks must not produce symbols
    assert!(!r.symbols.iter().any(|x| x.typ == "method" && x.name == b"static"));
    assert_eq!(
        paths(r.imports.iter().map(|i| &i.path)),
        ["java.util.List", "java.util.Map", "java.util.Collections.emptyList", "java.util.*"]
    );
}

/// A record's components are fields of the record, like C# positional record
/// parameters; generic and annotation arguments in their types are skipped,
/// and a compact record body's own members follow.
#[test]
fn parse_java_record_components() {
    let src = r#"public final class M {
  public record Node(BigInteger id, Map<BigInteger, List<String>> peers,
      @Ann(names = {"a", "b"}) Optional<Ballot> promised, int... rest) {
    public String toJson() { return ""; }
  }
  record Empty() implements Event {}
  public record Pair<A, B>(A fst, B snd) {}
}
"#;
    let r = parse_java(src.as_bytes());
    assert_tnlp(
        &r.symbols,
        &[
            ("class", "M", 1, -1),
            ("class", "Node", 2, 0),
            ("field", "id", 2, 1),
            ("field", "peers", 2, 1),
            ("field", "promised", 3, 1),
            ("field", "rest", 3, 1),
            ("method", "toJson", 4, 1),
            ("class", "Empty", 6, 0),
            ("class", "Pair", 7, 0),
            ("field", "fst", 7, 8),
            ("field", "snd", 7, 8),
        ],
    );
}
