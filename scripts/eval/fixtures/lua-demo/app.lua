-- Same-file rename oracle. `local function compute` plus an internal
-- caller. If rename misses the caller, `run()` raises "attempt to call
-- a nil value" and the script exits non-zero — a definitive miss
-- signal for the eval.

local function compute(x)
  return x * 2
end

local function greet(name)
  return "hello, " .. name
end

local function helper(a, b)
  return a + b
end

local function run()
  return compute(5) + helper(1, 2) + #greet("world")
end

assert(run() == 25, "rename broke caller binding")
print("ok")
