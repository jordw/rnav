class Animal
  def speak
    "noise"
  end
end

class Dog < Animal
  def speak
    super + " bark"
  end
end
