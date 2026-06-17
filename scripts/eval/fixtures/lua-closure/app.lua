-- Closure rename oracle. The outer function is renamed; the
-- captured upvalue inside the closure must keep working. Also tests
-- that an inner function name (returned from the factory) renames
-- cleanly when the call-site uses it.

local function make_counter()
  local n = 0
  return function()
    n = n + 1
    return n
  end
end

local function bump(c)
  return c()
end

local c = make_counter()
bump(c)
bump(c)
assert(bump(c) == 3, "closure upvalue or bump caller broken")
print("ok")
