const lib = @import("lib.zig");

pub fn callB() i32 {
    return lib.compute(3) * lib.compute(4);
}
