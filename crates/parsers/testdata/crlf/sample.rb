module M
  class K < Base
    X = <<~SQL
      select 1
    SQL
    def m(a)
      y = <<-EOS
        text
      EOS
      a + \
        1
    end

    def self.n; end
  end
end
def top
end
