//! Port of internal/codeindex/ondemand/parse_ruby_test.go and parse_ruby_dsl_test.go:
//! the Ruby parser's raw result (modules keep their raw "module" type here;
//! only the SymbolInfo adapter turns them into "class").
mod bsupport;
use bsupport::s;
use parsers::ruby::{parse_ruby, RubySymbol};
use std::collections::HashMap;

fn dump(syms: &[RubySymbol]) -> String {
    let mut out = String::new();
    for (i, x) in syms.iter().enumerate() {
        out += &format!("[{i}] {} {} L{}-{} parent={}\n", x.typ, s(&x.name), x.start_line, x.end_line, x.parent);
    }
    out
}

/// rubySyms: name -> symbol, the last one of a name wins.
fn ruby_syms(src: &str) -> HashMap<String, RubySymbol> {
    let mut out = HashMap::new();
    for x in parse_ruby(src.as_bytes()).symbols {
        out.insert(s(&x.name), x);
    }
    out
}

#[test]
fn parse_ruby_fixture() {
    let src = r#"# top comment
require 'json'
require_relative '../lib/foo'

module Outer
  class Thing < Base
    SOMETHING = "class Fake  # this must not count"

    def initialize(name)
      @name = name
    end

    def self.build(*args)
      new(*args)
    end

    def size = @items.length

    def query(sql)
      result = connection.execute(<<~SQL)
        SELECT *
        FROM users
        WHERE name = 'def foo; end'
      SQL
      result
    end

    def divide(a, b)
      a / b / 2
    end

    def match?(s)
      s =~ /class \w+/
    end

    def each
      [1, 2, 3].each do |x|
        puts x if x > 1
      end
    end
  end

  module Helpers
    def self.noop; end
  end

  class Extra
    # Method with ! suffix (bang method)
    def save!
      true
    end

    # Setter method with = suffix
    def name=(val)
      @name = val
    end

    # %w[] word array containing def/class keywords — negative test.
    # Known gap: %w[] is not parsed as a literal; however, these keywords
    # appear inside a method body which the parser never descends into for
    # symbol extraction, so no spurious symbols are produced.
    def word_array_test
      words = %w[def foo class Bar]
      words
    end
  end
end

# =begin / =end block comment — correctly skipped by the parser.
=begin
class CommentedOut
  def ghost
  end
end
=end
"#;
    let r = parse_ruby(src.as_bytes());
    let got: Vec<(String, &str)> = r.symbols.iter().map(|x| (s(&x.name), x.typ)).collect();
    let want: Vec<(String, &str)> = [
        ("Outer", "module"),
        ("Thing", "class"),
        ("SOMETHING", "constant"),
        ("initialize", "method"),
        ("build", "method"),
        ("size", "method"),
        ("query", "method"),
        ("divide", "method"),
        ("match?", "method"),
        ("each", "method"),
        ("Helpers", "module"),
        ("noop", "method"),
        ("Extra", "class"),
        ("save!", "method"),
        ("name=", "method"),
        ("word_array_test", "method"),
    ]
    .iter()
    .map(|(n, t)| (n.to_string(), *t))
    .collect();
    assert_eq!(got, want, "{}", dump(&r.symbols));
    for x in &r.symbols {
        assert!(x.name != b"Fake" && x.name != b"foo", "spurious symbol from string/heredoc\n{}", dump(&r.symbols));
    }
    let imps: Vec<(&str, String)> = r.imports.iter().map(|i| (i.kind, s(&i.path))).collect();
    assert_eq!(imps, [("require", "json".to_string()), ("require_relative", "../lib/foo".to_string())]);
}

/// The members of `X = Data.define(...)` / `X = Struct.new(...)` are fields
/// of the constant, like attr_accessor's names; keyword options, the legacy
/// class-name string and other calls add none.
#[test]
fn parse_ruby_value_class_members() {
    let src = r#"module M
  Entry = ::Data.define(:term, :cmd)
  Empty = ::Data.define
  Point = Struct.new(:x, :y, keyword_init: true) do
    def norm = x + y
  end
  Legacy = Struct.new("Legacy", :a)
  Multi = Data.define(
    :first,
    :second,
  )
  Other = Foo.new(:not_a_field)
  Bare = Data.define :p
end
"#;
    let r = parse_ruby(src.as_bytes());
    let got: Vec<(&str, String, i64, i64)> =
        r.symbols.iter().map(|x| (x.typ, s(&x.name), x.start_line, x.parent)).collect();
    let want: Vec<(&str, String, i64, i64)> = [
        ("module", "M", 1, -1),
        ("constant", "Entry", 2, 0),
        ("field", "term", 2, 1),
        ("field", "cmd", 2, 1),
        ("constant", "Empty", 3, 0),
        ("constant", "Point", 4, 0),
        ("field", "x", 4, 5),
        ("field", "y", 4, 5),
        ("method", "norm", 5, 0),
        ("constant", "Legacy", 7, 0),
        ("field", "a", 7, 9),
        ("constant", "Multi", 8, 0),
        ("field", "first", 9, 11),
        ("field", "second", 10, 11),
        ("constant", "Other", 12, 0),
        ("constant", "Bare", 13, 0),
        ("field", "p", 13, 15),
    ]
    .iter()
    .map(|(t, n, l, p)| (*t, n.to_string(), *l, *p))
    .collect();
    assert_eq!(got, want, "{}", dump(&r.symbols));
}

// ---- parse_ruby_dsl_test.go ----

#[test]
fn parse_ruby_define_method() {
    let src = r#"class Photo
  define_method(:thumb) do |size|
    resize(size)
  end
  define_method :label, -> { name }
  alias_method :caption, :label
  scope :recent, -> { where(x: 1) }
  has_many :comments

  def after
  end
end

define_method(:top) { 1 }
"#;
    let syms = ruby_syms(src);
    for (name, a, b) in [("thumb", 2, 4), ("label", 5, 5), ("caption", 6, 6), ("after", 10, 11)] {
        let x = syms.get(name).unwrap_or_else(|| panic!("missing symbol {name}"));
        assert_eq!((x.typ, x.start_line, x.end_line), ("method", a, b), "{name}");
    }
    // Library calls get only the generic "declared" kind, never a method/field
    // kind of their own. A top-level define_method has no receiver class.
    assert_eq!(syms.get("recent").map(|x| x.typ), Some("declared"));
    assert_eq!(syms.get("comments").map(|x| x.typ), Some("declared"));
    assert!(!syms.contains_key("top"), "top-level define_method recorded");
    assert_eq!(syms["Photo"].end_line, 12, "block stack unbalanced");
}

#[test]
fn parse_ruby_symbol_decl() {
    let src = r#"class Photo < Base
  has_many :comments, -> { order(:id) }, dependent: :destroy
  delegate :url, :size, to: :image
  const(:width, Integer)
  alias :caption :title
  private :helper
  validates_presence_of :title
  record.save :now
  x = foo :bar
  self.table :t
  a_label :sym

  def helper
    run :not_a_decl
  end
end

has_one :top_level
"#;
    let mut got: HashMap<String, i64> = HashMap::new();
    for x in parse_ruby(src.as_bytes()).symbols {
        if x.typ == "declared" {
            got.insert(s(&x.name), x.start_line);
        }
    }
    let want: HashMap<String, i64> = [
        ("comments", 2),
        ("url", 3),
        ("size", 3),
        ("width", 4),
        ("caption", 5),
        // validates_presence_of: a reference, but lexically identical
        ("title", 7),
        ("sym", 11),
    ]
    .iter()
    .map(|(n, l)| (n.to_string(), *l))
    .collect();
    assert_eq!(got, want);
    let h = &ruby_syms(src)["helper"];
    assert_eq!((h.typ, h.start_line, h.end_line), ("method", 13, 15), "block stack unbalanced?");
}

#[test]
fn parse_ruby_symbol_decl_not_in_blocks() {
    let src = r#"class PhotosTest < Test
  fixtures :photos
  test "shows" do
    assert_response :success
  end
  setup do
    sign_in :admin
  end
end
"#;
    let got: Vec<String> =
        parse_ruby(src.as_bytes()).symbols.iter().filter(|x| x.typ == "declared").map(|x| s(&x.name)).collect();
    assert_eq!(got, ["photos"]);
}
