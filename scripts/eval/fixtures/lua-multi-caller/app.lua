-- Multi-caller across multiple files. Renaming `compute` in lib.lua
-- must update every property-access call site in every caller.

local a = dofile("./caller_a.lua")
local b = dofile("./caller_b.lua")

assert(a.run() == 12, "caller_a chain broken")
assert(b.run() == 20, "caller_b chain broken")
print("ok")
