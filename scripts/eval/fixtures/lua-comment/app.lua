-- Comment-only mention. Another file mentions `compute` ONLY
-- inside a comment. Rename must NOT rewrite the comment so
-- round-trip stays clean.

-- This file uses compute below. The bare word compute appears
-- here in a comment but should remain untouched after rename.

local lib = dofile("./lib.lua")
assert(lib.compute(5) == 10, "rename missed real call")
print("ok")
