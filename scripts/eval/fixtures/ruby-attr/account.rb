class Account
  attr_reader :balance

  def initialize(b)
    @balance = b
  end

  def show
    "balance is #{@balance}"
  end
end
