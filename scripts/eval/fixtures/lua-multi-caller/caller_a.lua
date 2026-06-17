local M = {}
local lib = dofile("./lib.lua")

function M.run()
  return lib.compute(1) + lib.compute(2) + lib.compute(3)
end

return M
