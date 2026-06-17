-- Varargs rename oracle. A function with `(...)` should rename
-- like any other free fn; the body uses `select` and `{...}` —
-- those are not refs to our symbol.

local function sum(...)
  local total = 0
  for i = 1, select("#", ...) do
    total = total + select(i, ...)
  end
  return total
end

local function run()
  return sum(1, 2, 3, 4)
end

assert(run() == 10, "varargs rename broke caller")
print("ok")
