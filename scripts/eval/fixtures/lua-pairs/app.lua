-- pairs() iteration. The function `compute` is registered as a
-- value in a dispatch table, then looked up by key and called.
-- The function name appears in the table literal as a value
-- expression, not as a key — rename should rewrite both the def
-- and the value reference.

local function compute(x)
  return x * 2
end

local handlers = {
  go = compute,
}

local function run()
  local total = 0
  for _, fn in pairs(handlers) do
    total = total + fn(5)
  end
  return total
end

assert(run() == 10, "compute reference in handler table broken")
print("ok")
