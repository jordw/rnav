require_relative "./store"

puts Store::Strategy.pick(5)
puts Store::Strategy.pick(-1)
