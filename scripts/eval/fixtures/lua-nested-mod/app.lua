-- Nested-table function. `M.utils.helper` is defined and called
-- through a two-step property access.

local M = {}
M.utils = {}

function M.utils.helper(x)
  return x + 1
end

function M.run()
  return M.utils.helper(9)
end

assert(M.run() == 10, "nested-table rename broke caller")
print("ok")
