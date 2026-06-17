// comptime generic function rename oracle. `id` is parameterized
// over `comptime T: type`. Rename must rewrite the def + every
// call site `id(T, x)`. Compile error on miss.

const std = @import("std");

fn id(comptime T: type, x: T) T {
    return x;
}

pub fn main() !void {
    if (id(i32, 5) != 5) return error.WrongInt;
    if (id(u64, 99) != 99) return error.WrongU64;
    if (id(bool, true) != true) return error.WrongBool;
}
