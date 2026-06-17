class Store
  module Strategy
    def self.pick(x)
      x > 0 ? :a : :b
    end
  end
end
