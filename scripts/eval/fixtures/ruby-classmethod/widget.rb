class Widget
  def self.build(n)
    Widget.new(n)
  end

  def initialize(n)
    @n = n
  end

  def n
    @n
  end
end
