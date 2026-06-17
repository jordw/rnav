require_relative "./greeter"

g = Greeter.new
# Call the alias — succeeds only if `:old_name` symbol literal in
# `alias_method :new_name, :old_name` was rewritten alongside the
# `def old_name` method during the rename. Otherwise alias_method
# raises NameError at class-load time and Ruby never reaches here.
puts g.new_name
