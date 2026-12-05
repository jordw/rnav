class Shapes
  Point = Struct.new(: , :x, "A\"b", 'c', keyword_init: true)
  Pair = ::Data.define(:left,
    :right)
  attr_reader 'foo', "bar?", "bad name", "", "esc\\q", :baz!
  has :"=", :""
  has :ok=, :fine
  define_method
  define_method()
  define_method(:dyn) { 1 }
  alias_method :b, :a
end
