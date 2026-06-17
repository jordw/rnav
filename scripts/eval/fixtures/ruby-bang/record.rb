class Record
  def initialize
    @saved = false
  end

  def save!
    @saved = true
    self
  end

  def saved?
    @saved
  end
end
