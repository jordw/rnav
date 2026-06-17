-- Shadow-param oracle. The free fn `compute` is shadowed by a
-- function param of the same name in `apply`. Renaming the outer
-- `compute` must NOT touch the parameter or its in-scope use.

local function compute(x)
  return x * 2
end

local function apply(compute, v)
  -- here `compute` is the parameter, not the outer fn.
  return compute(v) + 1
end

local function run()
  return compute(5) + apply(function(x) return x + 100 end, 7)
end

assert(run() == 118, "shadow-param rename clobbered the param")
print("ok")
