require_relative "./parts"

module Helpers
  def self.combine(a, b)
    Parts.scale(a) + Parts.scale(b)
  end
end
