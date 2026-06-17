def with_logger(&blk)
  blk.call("logged")
end
