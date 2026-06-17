-- Metatable __index dispatch. Renaming a method on the class must
-- rewrite call-sites that go through the metatable. obj:greet()
-- looks up greet on the metatable's __index = Class.

local Class = {}
Class.__index = Class

function Class.new()
  local self = setmetatable({}, Class)
  return self
end

function Class:greet(name)
  return "hello, " .. name
end

local obj = Class.new()
assert(obj:greet("world") == "hello, world", "metatable dispatch broken")
print("ok")
