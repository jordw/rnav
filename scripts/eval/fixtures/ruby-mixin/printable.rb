module Printable
  def render
    "rendered"
  end
end

class Doc
  include Printable
end

class Note
  include Printable
end
