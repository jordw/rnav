def helper(x)
  x + 1
end

def run_all
  a = helper(1)
  b = helper(2)
  c = helper(3)
  d = helper(4)
  a + b + c + d
end

puts run_all if __FILE__ == $0
