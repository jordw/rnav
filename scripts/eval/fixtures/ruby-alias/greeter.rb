class Greeter
  def old_name
    "hello from method"
  end

  alias_method :new_name, :old_name
end
