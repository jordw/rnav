//! Port of internal/codeindex/ondemand/parse_swift_test.go: Swift parser raw results.
mod bsupport;
use bsupport::*;
use parsers::swift::parse_swift;

#[test]
fn parse_swift_fixture() {
    let src = r#"import Foundation
import UIKit

// class Fake
/* struct AlsoFake */

public class Widget<T: Comparable>: Base, Codable {
    private let name: String

    public init(name: String) {
        self.name = name
    }

    deinit {
        print("bye")
    }

    public func doWork(x: Int) -> String {
        let s = "class Fake {}"
        return s
    }

    static func create(name: String) -> Widget {
        return Widget(name: name)
    }

    public override func description() -> String {
        return name
    }

    // subscript — correctly recorded as symbol
    subscript(index: Int) -> T {
        return items[index]
    }
}

public struct Point {
    var x: Double
    var y: Double

    // computed property (known gap: not recorded as symbol)
    var area: Double { return x * y }
}

public enum Direction {
    case north, south, east, west

    func label() -> String {
        return String(describing: self)
    }
}

public protocol Drawable {
    func draw()
}

extension Widget: Drawable {
    func draw() {}
}

func freeFunction() -> Int {
    return 42
}
"#;
    let r = parse_swift(src.as_bytes());
    assert_types_names(
        &r.symbols,
        &[
            ("class", "Widget"),
            ("field", "name"),
            ("method", "init"),
            ("method", "deinit"),
            ("function", "doWork"),
            ("function", "create"),
            ("function", "description"),
            ("function", "subscript"),
            ("class", "Point"),
            ("field", "x"),
            ("field", "y"),
            ("field", "area"),
            ("class", "Direction"),
            ("constant", "north"),
            ("constant", "south"),
            ("constant", "east"),
            ("constant", "west"),
            ("function", "label"),
            ("class", "Drawable"),
            ("function", "draw"),
            ("impl", "Widget"),
            ("function", "draw"),
            ("function", "freeFunction"),
        ],
    );
    assert_none_named(&r.symbols, &["Fake", "AlsoFake"]);
    assert_eq!(paths(r.imports.iter().map(|i| &i.path)), ["Foundation", "UIKit"]);
}
