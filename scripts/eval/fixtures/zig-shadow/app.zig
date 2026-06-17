// Param-shadow rename oracle. The free function `magnitude` takes a
// param named `value`, intentionally shadowing nothing at the
// top level (Zig forbids local-decl shadowing). Renaming
// `magnitude` must rewrite def + caller; renaming `value` (a
// param) is scoped to the function body.

const std = @import("std");

fn magnitude(value: i32) i32 {
    // The param `value` is the only `value` in scope here.
    if (value < 0) return -value;
    return value;
}

pub fn main() !void {
    if (magnitude(-7) != 7) return error.WrongNeg;
    if (magnitude(3) != 3) return error.WrongPos;
}
