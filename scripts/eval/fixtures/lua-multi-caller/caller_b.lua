local M = {}
local lib = dofile("./lib.lua")

function M.run()
  local sum = 0
  for i = 1, 4 do
    sum = sum + lib.compute(i)
  end
  return sum
end

return M
