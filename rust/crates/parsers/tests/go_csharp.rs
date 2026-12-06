//! Port of internal/codeindex/ondemand/parse_csharp_test.go: C# parser raw results.
mod bsupport;
use bsupport::*;
use parsers::csharp::parse_csharp;

#[test]
fn parse_csharp_fixture() {
    let src = r#"using System;
using System.Collections.Generic;
using static System.Math;

namespace MyApp.Models
{
    public class Widget<T> : Base, IWidget where T : IComparable
    {
        private readonly string _name;

        public Widget(string name)
        {
            _name = name;
        }

        public string Name { get; set; }

        public async Task<List<T>> GetItems(int count)
        {
            var s = "class Fake {}";
            return new List<T>();
        }

        public static Widget<T> Create(string name) => new(name);

        public abstract void DoWork();

        // Expression-bodied property getter — correctly recorded as symbol
        public int Count => _items.Length;

        // Event declaration — correctly recorded as symbol
        public event EventHandler Changed;

        public interface ICallback
        {
            void OnComplete(string result);
        }

        public enum Status
        {
            Active,
            Inactive
        }

        public record Point(double X, double Y);

        private class Inner
        {
            void Helper() {}
        }
    }

    public struct Vector3
    {
        public float X, Y, Z;
    }
}

namespace FileScopedNs;

public class TopLevel
{
    public void Run() {}
}

// partial class — "partial" is a modifier; parser should still produce "class"
partial class Widget { }
"#;
    let r = parse_csharp(src.as_bytes());
    assert_types_names(
        &r.symbols,
        &[
            ("class", "MyApp.Models"),
            ("class", "Widget"),
            ("method", "Widget"),
            ("method", "Name"),
            ("method", "GetItems"),
            ("method", "Create"),
            ("method", "DoWork"),
            ("method", "Count"),
            ("method", "Changed"),
            ("class", "ICallback"),
            ("method", "OnComplete"),
            ("class", "Status"),
            ("constant", "Active"),
            ("constant", "Inactive"),
            ("class", "Point"),
            ("field", "X"),
            ("field", "Y"),
            ("class", "Inner"),
            ("method", "Helper"),
            ("class", "Vector3"),
            ("class", "FileScopedNs"),
            ("class", "TopLevel"),
            ("method", "Run"),
            ("class", "Widget"),
        ],
    );
    assert_none_named(&r.symbols, &["Fake"]);
    assert_eq!(
        paths(r.imports.iter().map(|i| &i.path)),
        ["System", "System.Collections.Generic", "System.Math"]
    );
}
