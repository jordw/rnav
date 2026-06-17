-- Module-pattern rename oracle. Renaming `compute` rewrites both the
-- def (`function M.compute`) and the property-access caller
-- (`M.compute(5)`). A miss raises "attempt to call a nil value" when
-- M.run() is invoked.

local M = {}

function M.compute(x)
  return x * 2
end

-- static-style helper (not a method): just a function on the module.
function M.format(n)
  return "value=" .. tostring(n)
end

function M.run()
  return M.format(M.compute(5))
end

assert(M.run() == "value=10", "rename broke M.compute caller")
print("ok")
