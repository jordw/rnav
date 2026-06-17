-- Single file with many internal calls to one symbol. Tests
-- that all 8 callsites in one file get rewritten.

local function compute(x)
  return x * 2
end

local function run()
  local total = 0
  total = total + compute(1)
  total = total + compute(2)
  total = total + compute(3)
  total = total + compute(4)
  total = total + compute(5)
  total = total + compute(6)
  total = total + compute(7)
  total = total + compute(8)
  return total
end

assert(run() == 72, "missed a caller in single file")
print("ok")
