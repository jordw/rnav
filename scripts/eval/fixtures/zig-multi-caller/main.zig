// Multi-caller oracle. `compute` is called from 4 files.
// Rename must rewrite all 4 callers + the def in lib.zig.

const std = @import("std");
const a = @import("caller_a.zig");
const b = @import("caller_b.zig");
const c = @import("caller_c.zig");
const lib = @import("lib.zig");

pub fn main() !void {
    if (a.callA() != 6) return error.WrongA;
    if (b.callB() != 48) return error.WrongB;
    if (c.callC() != 10) return error.WrongC;
    if (lib.compute(7) != 14) return error.WrongDirect;
}
