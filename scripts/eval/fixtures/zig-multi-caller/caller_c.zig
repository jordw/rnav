const lib = @import("lib.zig");

pub fn callC() i32 {
    return lib.compute(5);
}
