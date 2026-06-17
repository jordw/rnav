-- Metamethod oracle. `__add` and `__call` are special metamethod
-- keys; they are NOT regular methods one would rename. We instead
-- rename a regular method `bump` defined alongside them, ensuring
-- the metamethod entries stay untouched.

local Vec = {}
Vec.__index = Vec

function Vec.new(x)
  return setmetatable({ x = x }, Vec)
end

function Vec.__add(a, b)
  return Vec.new(a.x + b.x)
end

function Vec:bump(n)
  self.x = self.x + n
  return self
end

local a = Vec.new(1)
local b = Vec.new(2)
local c = a + b
assert(c.x == 3, "metamethod __add broken")
c:bump(10)
assert(c.x == 13, "bump broken")
print("ok")
