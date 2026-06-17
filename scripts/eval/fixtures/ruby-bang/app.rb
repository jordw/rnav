require_relative "./record"

r = Record.new
r.save!
puts r.saved?
