const lib = @import("lib.zig");

pub fn callA() i32 {
    return lib.compute(1) + lib.compute(2);
}
