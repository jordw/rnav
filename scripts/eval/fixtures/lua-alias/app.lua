-- Alias rename. A `local` binding aliases an existing fn,
-- and the alias is what gets called. Rename of the original
-- compute should NOT touch the local alias (different binding).

local function compute(x)
  return x * 2
end

local cmp = compute  -- alias to compute via assignment

local function run()
  return cmp(5) + compute(3)
end

assert(run() == 16, "alias broken")
print("ok")
