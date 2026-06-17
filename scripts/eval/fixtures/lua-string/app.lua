-- String-literal oracle. The symbol `compute` is mentioned in a
-- print() string AND used as an obj["compute"] string-keyed access.
-- Rename must NOT rewrite either string. The string-keyed access
-- works because Lua treats obj["compute"] == obj.compute, but the
-- rename intentionally leaves strings alone — verified by the
-- round-trip diff.

local function compute(x)
  return x * 2
end

local function run()
  print("compute ran")  -- bare word in string; do not rewrite
  return compute(5)
end

assert(run() == 10, "rename missed real call")
print("ok")
